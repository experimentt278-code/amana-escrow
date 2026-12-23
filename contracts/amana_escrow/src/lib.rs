#![no_std]

//! Amana escrow (أمانة).
//!
//! Milestone escrow and split payments for freelancers paid in a Stellar asset
//! (USDC on testnet in the reference deployment). A client locks a budget for a
//! job split into milestones. The freelancer delivers, the client releases one
//! milestone at a time. If the client goes quiet after the freelancer asks for
//! release, the freelancer can claim that milestone after a grace period.
//!
//! The point of the grace period is the asymmetry it removes: the client keeps
//! control of the money while work is unclaimed, but cannot hold a finished
//! milestone hostage indefinitely.

use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, token, Address, Env, Vec,
};

/// Ledgers the client has to answer a release request before the freelancer can
/// claim the milestone. Stellar closes a ledger about every 5 seconds, so this
/// is roughly one day.
pub const GRACE_LEDGERS: u32 = 17_280;

/// Ceiling on the platform fee: 10%.
pub const MAX_FEE_BPS: u32 = 1_000;

const BPS_DENOM: i128 = 10_000;

const TTL_THRESHOLD: u32 = 100;
const TTL_EXTEND: u32 = 518_400;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Status {
    /// Funded and waiting for the client to release.
    Pending,
    /// The freelancer asked for release; the grace clock is running.
    Requested,
    /// Paid to the freelancer.
    Released,
    /// Returned to the client.
    Refunded,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Milestone {
    pub amount: i128,
    pub status: Status,
    /// Ledger at which the freelancer asked for release, 0 while pending.
    pub requested_ledger: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Escrow {
    pub id: u32,
    pub client: Address,
    pub freelancer: Address,
    pub token: Address,
    pub total: i128,
    pub funded: bool,
    pub milestones: Vec<Milestone>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Payee {
    pub address: Address,
    pub amount: i128,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Treasury,
    FeeBps,
    NextId,
    Escrow(u32),
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialised = 1,
    NotInitialised = 2,
    FeeTooHigh = 3,
    NoMilestones = 4,
    BadAmount = 5,
    NoEscrow = 6,
    BadIndex = 7,
    AlreadyFunded = 8,
    NotFunded = 9,
    WrongState = 10,
    GraceNotOver = 11,
    NotClient = 12,
    NotFreelancer = 13,
    EmptySplit = 14,
    Overflow = 15,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowCreated {
    #[topic]
    pub id: u32,
    pub client: Address,
    pub freelancer: Address,
    pub total: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowFunded {
    #[topic]
    pub id: u32,
    pub total: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MilestoneReleased {
    #[topic]
    pub id: u32,
    pub index: u32,
    pub freelancer_paid: i128,
    pub fee_paid: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MilestoneRefunded {
    #[topic]
    pub id: u32,
    pub index: u32,
    pub client_paid: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitPaid {
    #[topic]
    pub from: Address,
    pub token: Address,
    pub total: i128,
    pub payees: u32,
}

#[contract]
pub struct AmanaEscrow;

#[contractimpl]
impl AmanaEscrow {
    /// One-time setup. `admin` can change the fee; `treasury` receives it.
    pub fn init(env: Env, admin: Address, treasury: Address, fee_bps: u32) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialised);
        }
        if fee_bps > MAX_FEE_BPS {
            return Err(Error::FeeTooHigh);
        }
        admin.require_auth();
        let s = env.storage().instance();
        s.set(&DataKey::Admin, &admin);
        s.set(&DataKey::Treasury, &treasury);
        s.set(&DataKey::FeeBps, &fee_bps);
        s.set(&DataKey::NextId, &0u32);
        s.extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// The client opens an escrow with one amount per milestone. Nothing is
    /// transferred yet; `fund` does that, so a client can create and review
    /// before any money moves.
    pub fn create_escrow(
        env: Env,
        client: Address,
        freelancer: Address,
        token: Address,
        amounts: Vec<i128>,
    ) -> Result<u32, Error> {
        client.require_auth();
        if amounts.is_empty() {
            return Err(Error::NoMilestones);
        }
        let mut total: i128 = 0;
        let mut milestones = Vec::new(&env);
        for amount in amounts.iter() {
            if amount <= 0 {
                return Err(Error::BadAmount);
            }
            total = total.checked_add(amount).ok_or(Error::Overflow)?;
            milestones.push_back(Milestone {
                amount,
                status: Status::Pending,
                requested_ledger: 0,
            });
        }
        let id: u32 = env
            .storage()
            .instance()
            .get(&DataKey::NextId)
            .ok_or(Error::NotInitialised)?;
        let escrow = Escrow {
            id,
            client: client.clone(),
            freelancer: freelancer.clone(),
            token,
            total,
            funded: false,
            milestones,
        };
        let key = DataKey::Escrow(id);
        env.storage().persistent().set(&key, &escrow);
        env.storage().persistent().extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        env.storage().instance().set(&DataKey::NextId, &(id + 1));
        env.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);

        EscrowCreated {
            id,
            client,
            freelancer,
            total,
        }
        .publish(&env);
        Ok(id)
    }

    /// The client moves the whole budget into the contract. One transfer, so a
    /// freelancer can see the money exists before starting.
    pub fn fund(env: Env, id: u32, client: Address) -> Result<(), Error> {
        client.require_auth();
        let mut escrow = read_escrow(&env, id)?;
        if escrow.client != client {
            return Err(Error::NotClient);
        }
        if escrow.funded {
            return Err(Error::AlreadyFunded);
        }
        token::TokenClient::new(&env, &escrow.token).transfer(
            &client,
            &env.current_contract_address(),
            &escrow.total,
        );
        escrow.funded = true;
        let key = DataKey::Escrow(id);
        env.storage().persistent().set(&key, &escrow);
        env.storage().persistent().extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);

        EscrowFunded {
            id,
            total: escrow.total,
        }
        .publish(&env);
        Ok(())
    }

    /// The freelancer marks a milestone delivered and asks for release. From
    /// here the client can release, and the grace clock is running.
    pub fn request_release(env: Env, id: u32, index: u32, freelancer: Address) -> Result<(), Error> {
        freelancer.require_auth();
        let mut escrow = read_escrow(&env, id)?;
        if escrow.freelancer != freelancer {
            return Err(Error::NotFreelancer);
        }
        if !escrow.funded {
            return Err(Error::NotFunded);
        }
        let mut m = get_milestone(&escrow, index)?;
        if m.status != Status::Pending {
            return Err(Error::WrongState);
        }
        m.status = Status::Requested;
        m.requested_ledger = env.ledger().sequence();
        set_milestone(&mut escrow, index, m);
        write_escrow(&env, &escrow);
        Ok(())
    }

    /// The client releases one milestone. The platform fee is taken from that
    /// milestone only.
    pub fn release(env: Env, id: u32, index: u32, client: Address) -> Result<(), Error> {
        client.require_auth();
        let escrow = read_escrow(&env, id)?;
        if escrow.client != client {
            return Err(Error::NotClient);
        }
        if !escrow.funded {
            return Err(Error::NotFunded);
        }
        let m = get_milestone(&escrow, index)?;
        if m.status != Status::Pending && m.status != Status::Requested {
            return Err(Error::WrongState);
        }
        pay_milestone(&env, &escrow, index, m)
    }

    /// The freelancer claims a milestone the client has left unanswered past
    /// the grace period. Anyone may call it, but it always pays the freelancer.
    pub fn claim_after_grace(env: Env, id: u32, index: u32) -> Result<(), Error> {
        let escrow = read_escrow(&env, id)?;
        if !escrow.funded {
            return Err(Error::NotFunded);
        }
        let m = get_milestone(&escrow, index)?;
        if m.status != Status::Requested {
            return Err(Error::WrongState);
        }
        let due = m.requested_ledger.saturating_add(GRACE_LEDGERS);
        if env.ledger().sequence() < due {
            return Err(Error::GraceNotOver);
        }
        pay_milestone(&env, &escrow, index, m)
    }

    /// The client takes back a milestone the freelancer has not claimed yet.
    /// A requested milestone cannot be refunded: once the freelancer asks, the
    /// money is theirs to receive or to leave.
    pub fn refund(env: Env, id: u32, index: u32, client: Address) -> Result<(), Error> {
        client.require_auth();
        let mut escrow = read_escrow(&env, id)?;
        if escrow.client != client {
            return Err(Error::NotClient);
        }
        if !escrow.funded {
            return Err(Error::NotFunded);
        }
        let mut m = get_milestone(&escrow, index)?;
        if m.status != Status::Pending {
            return Err(Error::WrongState);
        }
        m.status = Status::Refunded;
        set_milestone(&mut escrow, index, m.clone());
        write_escrow(&env, &escrow);
        token::TokenClient::new(&env, &escrow.token).transfer(
            &env.current_contract_address(),
            &client,
            &m.amount,
        );

        MilestoneRefunded {
            id,
            index,
            client_paid: m.amount,
        }
        .publish(&env);
        Ok(())
    }

    /// Splits one payment across several people in a single transaction. Used
    /// by collectives where a client pays a group rather than one person.
    pub fn split_pay(
        env: Env,
        from: Address,
        token: Address,
        payees: Vec<Payee>,
    ) -> Result<i128, Error> {
        from.require_auth();
        if payees.is_empty() {
            return Err(Error::EmptySplit);
        }
        let token_client = token::TokenClient::new(&env, &token);
        let mut total: i128 = 0;
        for p in payees.iter() {
            if p.amount <= 0 {
                return Err(Error::BadAmount);
            }
            total = total.checked_add(p.amount).ok_or(Error::Overflow)?;
            token_client.transfer(&from, &p.address, &p.amount);
        }
        SplitPaid {
            from,
            token,
            total,
            payees: payees.len(),
        }
        .publish(&env);
        Ok(total)
    }

    // ---- views ----

    pub fn get_escrow(env: Env, id: u32) -> Result<Escrow, Error> {
        read_escrow(&env, id)
    }

    pub fn escrow_count(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::NextId)
            .unwrap_or(0)
    }

    pub fn fee_bps(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::FeeBps)
            .unwrap_or(0)
    }

    pub fn treasury(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Treasury)
            .ok_or(Error::NotInitialised)
    }

    pub fn admin(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialised)
    }

    /// Admin only, capped at MAX_FEE_BPS. Applies to future releases.
    pub fn set_fee(env: Env, admin: Address, fee_bps: u32) -> Result<(), Error> {
        admin.require_auth();
        let stored: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialised)?;
        if stored != admin {
            return Err(Error::NotClient);
        }
        if fee_bps > MAX_FEE_BPS {
            return Err(Error::FeeTooHigh);
        }
        env.storage().instance().set(&DataKey::FeeBps, &fee_bps);
        env.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }
}

fn read_escrow(env: &Env, id: u32) -> Result<Escrow, Error> {
    let key = DataKey::Escrow(id);
    let escrow = env
        .storage()
        .persistent()
        .get(&key)
        .ok_or(Error::NoEscrow)?;
    env.storage().persistent().extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
    Ok(escrow)
}

fn write_escrow(env: &Env, escrow: &Escrow) {
    let key = DataKey::Escrow(escrow.id);
    env.storage().persistent().set(&key, escrow);
    env.storage().persistent().extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
}

fn get_milestone(escrow: &Escrow, index: u32) -> Result<Milestone, Error> {
    escrow.milestones.get(index).ok_or(Error::BadIndex)
}

fn set_milestone(escrow: &mut Escrow, index: u32, m: Milestone) {
    escrow.milestones.set(index, m);
}

fn pay_milestone(env: &Env, escrow: &Escrow, index: u32, m: Milestone) -> Result<(), Error> {
    let fee_bps: u32 = env
        .storage()
        .instance()
        .get(&DataKey::FeeBps)
        .unwrap_or(0);
    let fee = m.amount * (fee_bps as i128) / BPS_DENOM;
    let to_freelancer = m.amount - fee;

    let token_client = token::TokenClient::new(env, &escrow.token);
    let this = env.current_contract_address();
    token_client.transfer(&this, &escrow.freelancer, &to_freelancer);
    if fee > 0 {
        let treasury: Address = env
            .storage()
            .instance()
            .get(&DataKey::Treasury)
            .ok_or(Error::NotInitialised)?;
        token_client.transfer(&this, &treasury, &fee);
    }

    let mut updated = read_escrow(env, escrow.id)?;
    let mut released = m;
    released.status = Status::Released;
    set_milestone(&mut updated, index, released);
    write_escrow(env, &updated);

    MilestoneReleased {
        id: escrow.id,
        index,
        freelancer_paid: to_freelancer,
        fee_paid: fee,
    }
    .publish(env);
    Ok(())
}

mod test;
