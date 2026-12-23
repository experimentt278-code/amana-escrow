#![cfg(test)]

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger as _},
    token::{StellarAssetClient, TokenClient},
    vec, Env,
};

struct Setup {
    env: Env,
    client: AmanaEscrowClient<'static>,
    contract_id: Address,
    token: Address,
    payer: Address,
    worker: Address,
    treasury: Address,
    admin: Address,
}

fn setup() -> Setup {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let treasury = Address::generate(&env);
    let payer = Address::generate(&env);
    let worker = Address::generate(&env);

    let contract_id = env.register(AmanaEscrow, ());
    let client = AmanaEscrowClient::new(&env, &contract_id);

    // A Stellar asset contract stands in for USDC: same interface the real one
    // has, so the escrow code paths are the ones that run in production.
    let sac = env.register_stellar_asset_contract_v2(admin.clone());
    let token = sac.address();
    let token_admin = StellarAssetClient::new(&env, &token);
    token_admin.mint(&payer, &10_000);

    client.init(&admin, &treasury, &250); // 2.5%

    Setup {
        env,
        client,
        contract_id,
        token,
        payer,
        worker,
        treasury,
        admin,
    }
}

fn balance(s: &Setup, who: &Address) -> i128 {
    TokenClient::new(&s.env, &s.token).balance(who)
}

#[test]
fn happy_path_releases_each_milestone_and_pays_the_fee() {
    let s = setup();
    let amounts = vec![&s.env, 1_000i128, 2_000, 3_000];
    let id = s
        .client
        .create_escrow(&s.payer, &s.worker, &s.token, &amounts);
    assert_eq!(id, 0);

    s.client.fund(&id, &s.payer);
    assert_eq!(balance(&s, &s.payer), 4_000);
    assert_eq!(balance(&s, &s.contract_id), 6_000);

    // Client releases the first milestone straight away.
    s.client.release(&id, &0, &s.payer);
    assert_eq!(balance(&s, &s.worker), 975); // 1000 - 2.5%
    assert_eq!(balance(&s, &s.treasury), 25);

    // Freelancer asks, client answers.
    s.client.request_release(&id, &1, &s.worker);
    s.client.release(&id, &1, &s.payer);
    assert_eq!(balance(&s, &s.worker), 975 + 1_950);

    // Freelancer asks, client goes quiet, grace runs out.
    s.client.request_release(&id, &2, &s.worker);
    let escrow = s.client.get_escrow(&id);
    let due = escrow.milestones.get(2).unwrap().requested_ledger + GRACE_LEDGERS;
    s.env.ledger().set_sequence_number(due);
    s.client.claim_after_grace(&id, &2);
    assert_eq!(balance(&s, &s.worker), 975 + 1_950 + 2_925);
    assert_eq!(balance(&s, &s.treasury), 150);

    // Contract holds nothing once every milestone is released.
    assert_eq!(balance(&s, &s.contract_id), 0);

    let escrow = s.client.get_escrow(&id);
    assert!(escrow.funded);
    assert_eq!(escrow.total, 6_000);
    for m in escrow.milestones.iter() {
        assert_eq!(m.status, Status::Released);
    }
}

#[test]
fn claim_before_grace_fails() {
    let s = setup();
    let id = s
        .client
        .create_escrow(&s.payer, &s.worker, &s.token, &vec![&s.env, 500i128]);
    s.client.fund(&id, &s.payer);
    s.client.request_release(&id, &0, &s.worker);
    let res = s.client.try_claim_after_grace(&id, &0);
    assert_eq!(res, Err(Ok(Error::GraceNotOver)));
}

#[test]
fn client_can_refund_a_milestone_the_freelancer_has_not_claimed() {
    let s = setup();
    let id = s
        .client
        .create_escrow(&s.payer, &s.worker, &s.token, &vec![&s.env, 800i128]);
    s.client.fund(&id, &s.payer);
    s.client.refund(&id, &0, &s.payer);
    assert_eq!(balance(&s, &s.payer), 10_000);
    assert_eq!(balance(&s, &s.contract_id), 0);
    let escrow = s.client.get_escrow(&id);
    assert_eq!(escrow.milestones.get(0).unwrap().status, Status::Refunded);
}

#[test]
fn a_requested_milestone_cannot_be_refunded() {
    let s = setup();
    let id = s
        .client
        .create_escrow(&s.payer, &s.worker, &s.token, &vec![&s.env, 800i128]);
    s.client.fund(&id, &s.payer);
    s.client.request_release(&id, &0, &s.worker);
    let res = s.client.try_refund(&id, &0, &s.payer);
    assert_eq!(res, Err(Ok(Error::WrongState)));
}

#[test]
fn only_the_client_can_release() {
    let s = setup();
    let stranger = Address::generate(&s.env);
    let id = s
        .client
        .create_escrow(&s.payer, &s.worker, &s.token, &vec![&s.env, 400i128]);
    s.client.fund(&id, &s.payer);
    let res = s.client.try_release(&id, &0, &stranger);
    assert_eq!(res, Err(Ok(Error::NotClient)));
    // And the freelancer cannot release on their own behalf.
    let res = s.client.try_release(&id, &0, &s.worker);
    assert_eq!(res, Err(Ok(Error::NotClient)));
}

#[test]
fn only_the_freelancer_can_request_release() {
    let s = setup();
    let id = s
        .client
        .create_escrow(&s.payer, &s.worker, &s.token, &vec![&s.env, 400i128]);
    s.client.fund(&id, &s.payer);
    let res = s.client.try_request_release(&id, &0, &s.payer);
    assert_eq!(res, Err(Ok(Error::NotFreelancer)));
}

#[test]
fn funding_twice_is_rejected() {
    let s = setup();
    let id = s
        .client
        .create_escrow(&s.payer, &s.worker, &s.token, &vec![&s.env, 400i128]);
    s.client.fund(&id, &s.payer);
    let res = s.client.try_fund(&id, &s.payer);
    assert_eq!(res, Err(Ok(Error::AlreadyFunded)));
}

#[test]
fn a_released_milestone_cannot_be_paid_twice() {
    let s = setup();
    let id = s
        .client
        .create_escrow(&s.payer, &s.worker, &s.token, &vec![&s.env, 400i128]);
    s.client.fund(&id, &s.payer);
    s.client.release(&id, &0, &s.payer);
    let res = s.client.try_release(&id, &0, &s.payer);
    assert_eq!(res, Err(Ok(Error::WrongState)));
    let res = s.client.try_claim_after_grace(&id, &0);
    assert_eq!(res, Err(Ok(Error::WrongState)));
}

#[test]
fn milestones_must_be_positive() {
    let s = setup();
    let res = s
        .client
        .try_create_escrow(&s.payer, &s.worker, &s.token, &vec![&s.env, 100i128, 0]);
    assert_eq!(res, Err(Ok(Error::BadAmount)));
    let res = s
        .client
        .try_create_escrow(&s.payer, &s.worker, &s.token, &Vec::new(&s.env));
    assert_eq!(res, Err(Ok(Error::NoMilestones)));
}

#[test]
fn fee_is_capped() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(AmanaEscrow, ());
    let client = AmanaEscrowClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let treasury = Address::generate(&env);
    let res = client.try_init(&admin, &treasury, &2_000);
    assert_eq!(res, Err(Ok(Error::FeeTooHigh)));
    client.init(&admin, &treasury, &1_000);
    assert_eq!(client.fee_bps(), 1_000);
}

#[test]
fn init_runs_once() {
    let s = setup();
    let res = s.client.try_init(&s.admin, &s.treasury, &100);
    assert_eq!(res, Err(Ok(Error::AlreadyInitialised)));
}

#[test]
fn split_pay_distributes_in_one_call() {
    let s = setup();
    let a = Address::generate(&s.env);
    let b = Address::generate(&s.env);
    let c = Address::generate(&s.env);
    let payees = vec![
        &s.env,
        Payee {
            address: a.clone(),
            amount: 600i128,
        },
        Payee {
            address: b.clone(),
            amount: 300i128,
        },
        Payee {
            address: c.clone(),
            amount: 100i128,
        },
    ];
    let total = s.client.split_pay(&s.payer, &s.token, &payees);
    assert_eq!(total, 1_000);
    assert_eq!(balance(&s, &a), 600);
    assert_eq!(balance(&s, &b), 300);
    assert_eq!(balance(&s, &c), 100);
    assert_eq!(balance(&s, &s.payer), 9_000);
}

#[test]
fn split_pay_rejects_empty_and_non_positive() {
    let s = setup();
    let res = s
        .client
        .try_split_pay(&s.payer, &s.token, &Vec::new(&s.env));
    assert_eq!(res, Err(Ok(Error::EmptySplit)));
    let bad = vec![
        &s.env,
        Payee {
            address: Address::generate(&s.env),
            amount: 0i128,
        },
    ];
    let res = s.client.try_split_pay(&s.payer, &s.token, &bad);
    assert_eq!(res, Err(Ok(Error::BadAmount)));
}

#[test]
fn unknown_escrow_and_index_are_rejected() {
    let s = setup();
    let res = s.client.try_get_escrow(&99);
    assert_eq!(res, Err(Ok(Error::NoEscrow)));
    let id = s
        .client
        .create_escrow(&s.payer, &s.worker, &s.token, &vec![&s.env, 100i128]);
    s.client.fund(&id, &s.payer);
    let res = s.client.try_release(&id, &7, &s.payer);
    assert_eq!(res, Err(Ok(Error::BadIndex)));
}
