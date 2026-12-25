# Amana escrow (أمانة)

## What this is

A freelancer in Cairo and a client in Berlin who have never met have no neutral
ground: the client will not send money before the work lands, and the freelancer
will not hand over the work before the money is there. Amana is that middle
ground on Stellar, the client locks the whole budget in a contract the freelancer
can see, and each milestone pays out when it lands, with a one-day escape hatch
if the client goes quiet.

Milestone escrow and split payments for freelancers paid in USDC on Stellar.
A client locks a budget for a job split into milestones. The freelancer asks for
release as each piece lands. If the client goes quiet after a request, the
freelancer can claim that milestone once a grace period passes.

The design answers one unfairness in freelance escrow: the client holds the
money while work is unclaimed, but cannot hold a finished milestone hostage.

Three cuts of the same 48-second walkthrough ship with this repo: `amana-demo.mp4` with English narration, `amana-demo-ar.mp4` with Egyptian Arabic narration, and `amana-demo-silent.mp4` with no audio. The picture is identical in all three. The Arabic cut is a product asset rather than a second entry video: the interface is Arabic-first and the pitch to Arab clients is made in Arabic.

## What it does

- **Create** an escrow with a client, a freelancer, a token and one amount per
  milestone. Nothing moves yet, so the terms can be reviewed first.
- **Fund** the whole budget in one transfer, so the freelancer sees the money is
  there before starting.
- **Request release**: the freelancer marks a milestone delivered.
- **Release**: the client pays that milestone. A platform fee, capped at 10%, is
  taken from the released milestone only and sent to the treasury.
- **Claim after grace**: if the client has not answered a request for
  `GRACE_LEDGERS` (17,280 ledgers, about a day), the freelancer can claim it.
- **Refund**: the client can take back a milestone the freelancer has not
  claimed. Once a milestone is requested, it can no longer be refunded.
- **Split pay**: one transaction pays several people exact amounts, for
  collectives where a client pays a group rather than one person.

Every state change emits an event (`escrow_created`, `escrow_funded`,
`milestone_released`, `milestone_refunded`, `split_paid`), so a client or a
freelancer can follow the money without trusting either party's word.

## Live on Stellar testnet

- Contract: `CCR2JQ36RK4U34RLUY37OKZRAWN4G3L6DV7BGWKYJFRPYEJ3BH76I5F2`
- Token used in the reference run: native XLM (testnet), which has the same
  Stellar asset contract interface as USDC. The contract takes any token address,
  so USDC is a parameter rather than a code change. A real USDC deployment would
  also need the issuer account and a trustline from every account that holds it:
  the contract never manages trustlines for its users.
- Explorer: <https://stellar.expert/explorer/testnet/contract/CCR2JQ36RK4U34RLUY37OKZRAWN4G3L6DV7BGWKYJFRPYEJ3BH76I5F2>

Reference run, in order:

| Step | Transaction |
| --- | --- |
| deploy + `init` (fee 250 bps) | [3fa9251](https://stellar.expert/explorer/testnet/tx/3fa925113e9369eec1b8f290d7175710370644fc06c54f462d9f8519c7c3d0c9) |
| `create_escrow` 1 + 2 XLM | [a4ff8e5](https://stellar.expert/explorer/testnet/tx/a4ff8e5a2293f96a82ffbaef30edf7198d0efb92dd1cbb6a1b1baa55c02c83b7) |
| `fund` | [9a5f9ae](https://stellar.expert/explorer/testnet/tx/9a5f9ae79ba2684d22b4489b3e88f76e5d2b273e2ec97bcc1363eb76f54cf509) |
| `request_release` milestone 0 | [5ea88d0](https://stellar.expert/explorer/testnet/tx/5ea88d0f952e9e53feec003db79f27a39c374a086ab0b9f9bd38af17670a027d) |
| `release` milestone 0 (0.975 to freelancer, 0.025 fee) | [2187dad](https://stellar.expert/explorer/testnet/tx/2187dad7b696ce0eae3a8a11fd71afa5ee3ee57e5da03c1d0ca14d12b88468f8) |
| `split_pay` 0.3 + 0.1 XLM to two payees | event `SplitPaid`, total 400,000 stroops |

`get_escrow(0)` afterwards returns milestone 0 `Released`, milestone 1 `Pending`,
`funded: true`, `total: 3000000` stroops (3 XLM).

## Run it

Requirements: Rust, the wasm target and the Stellar CLI.

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
rustup target add wasm32v1-none
curl -sSL -o stellar.tar.gz https://github.com/stellar/stellar-cli/releases/download/v30.1.0/stellar-cli-30.1.0-x86_64-unknown-linux-gnu.tar.gz
tar xzf stellar.tar.gz   # puts ./stellar on PATH
```

Tests (no network, no keys):

```bash
cargo test
```

Build and deploy to testnet:

```bash
stellar contract build
stellar keys generate deployer --network testnet --fund
stellar contract deploy \
  --wasm target/wasm32v1-none/release/amana_escrow.wasm \
  --source deployer --network testnet
stellar contract invoke --id <CONTRACT_ID> --source deployer --network testnet -- \
  init --admin <ADMIN> --treasury <TREASURY> --fee_bps 250
```

Then the escrow flow, one CLI call per actor:

```bash
stellar contract invoke --id <CONTRACT_ID> --source client --network testnet -- \
  create_escrow --client <CLIENT> --freelancer <WORKER> --token <TOKEN> --amounts '["10000000","20000000"]'
stellar contract invoke --id <CONTRACT_ID> --source client --network testnet -- \
  fund --id 0 --client <CLIENT>
stellar contract invoke --id <CONTRACT_ID> --source worker --network testnet -- \
  request_release --id 0 --index 0 --freelancer <WORKER>
stellar contract invoke --id <CONTRACT_ID> --source client --network testnet -- \
  release --id 0 --index 0 --client <CLIENT>
```

Amounts are in the token's smallest unit: 10,000,000 stroops is 1 USDC, because
USDC on Stellar uses 7 decimals.

## Tests

14 tests, all passing: the full happy path across three milestones including the
grace-period claim, refunds, and the cases that must fail (release by a stranger,
release by the freelancer, double funding, double release, refunding a requested
milestone, claiming before the grace period, zero and negative amounts, an empty
milestone list, a fee above the cap, a second `init`, an unknown escrow, an
out-of-range milestone, empty and non-positive splits).

## What it does not do

- It has never run on mainnet. There is no mainnet deployment and the testnet
  keys used here hold nothing of value.
- There is no dispute resolution: if a freelancer never asks for release and the
  client never refunds, the milestone simply sits in the contract.
- There is no partial release of a milestone, and no interest on locked funds.
- The platform fee is a single global rate set at `init`, not per job.
- `split_pay` takes no fee; it is a plain distribution.
- No front end is published yet. The interface is built against this contract
  locally.

## Interface

`ui/` is the Arabic-first interface (RTL, Vite, the
Stellar JS SDK, Freighter for signing). It has three screens: the escrow list,
a new-escrow form and a split-payment form. Amounts carry the unit the token
itself reports: the app asks the asset contract for its symbol and decimals, so
the same component reads `XLM` today and `USDC` when the token changes. The
native asset reports itself as `native`, which the app shows as `XLM`.

Reads need no wallet. Writes build the call, prepare it against the RPC, ask the
signer for a signature, submit it and wait for the ledger.

The interface's own transaction code, `src/chain.js`, was run against testnet
with a keypair signer (`scripts/prove-writes.mjs`) to prove the write path:

| Step | Transaction |
| --- | --- |
| `create_escrow` 0.2 + 0.4 XLM | [fe5708c](https://stellar.expert/explorer/testnet/tx/fe5708cff03a00d9a4e329a9a35ae7ac31944aead01f7d1d552aa9de248a5844) |
| `fund` | [b6f2d94](https://stellar.expert/explorer/testnet/tx/b6f2d94949c0462572bd9d39c81a8e0f46e7b1e98bc423f9bced2e1e7c3725bb) |
| `request_release` | [e5a3112](https://stellar.expert/explorer/testnet/tx/e5a3112ed0e29ff3a8969a77284f3dfedebf7072f464fedf016dd4714363fbc3) |
| `release` | [8727080](https://stellar.expert/explorer/testnet/tx/8727080a56997def023f7b423eb5af9504b743cd50220861ae8c64fa3311882b) |
| `split_pay` | [5a7f98e](https://stellar.expert/explorer/testnet/tx/5a7f98e453a66ff488fa206d94d5bc9f75e0a44267c440655e9af8313c346346) |

The wallet handshake itself is untested: the extension was not available in the
headless browser used for the screenshots. What is tested is everything up to
the signature and everything after it, since both paths share `invoke()` in
`src/chain.js` and differ only in the signer.

Run the interface with `cd ui && npm install && npm run dev`; `ui/README.md` has the details.

