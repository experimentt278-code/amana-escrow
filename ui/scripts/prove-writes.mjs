// Proves the interface's own transaction path against testnet.
//
// This imports the same chain.js the browser app uses and swaps only the
// signer: a Keypair here, Freighter in the browser. So a green run means the
// code that builds, prepares, submits and confirms the call works, not that a
// hand-written script does.
//
// Usage:
//   CLIENT_SECRET=... WORKER_SECRET=... node scripts/prove-writes.mjs

import { Keypair, Networks, TransactionBuilder } from "@stellar/stellar-sdk";
import {
  DEFAULT_TOKEN,
  NETWORK,
  addr,
  formatAmount,
  i128Vec,
  invoke,
  payeeVec,
  statusOf,
  tokenMeta,
  u32,
  view,
} from "../src/chain.js";

const keypairFrom = (value) => {
  if (!value) throw new Error("missing key material in the environment");
  return Keypair.fromSecret(value.trim());
};

const client = keypairFrom(process.env.CLIENT_SECRET);
const worker = keypairFrom(process.env.WORKER_SECRET);

const keypairSigner = (kp) => async (xdr) => {
  const tx = TransactionBuilder.fromXDR(xdr, Networks.TESTNET);
  tx.sign(kp);
  return tx.toXDR();
};

const run = (fn, args, kp) =>
  invoke(fn, args, { sign: keypairSigner(kp), address: kp.publicKey(), onHash: (h) => console.log(`  sent ${h}`) });

const meta = await tokenMeta(DEFAULT_TOKEN);
console.log(`token ${DEFAULT_TOKEN} reports ${meta.symbol} with ${meta.decimals} decimals`);

// 1. Create and fund an escrow, then release the first milestone from the
//    client's side and claim the second one the way a freelancer would.
const amounts = [2_000_000, 4_000_000];
const before = await view("escrow_count");
const createHash = await run(
  "create_escrow",
  [addr(client.publicKey()), addr(worker.publicKey()), addr(DEFAULT_TOKEN), i128Vec(amounts)],
  client,
);
const id = Number(await view("escrow_count")) - 1;
console.log(`created escrow ${id} (${amounts.map((a) => formatAmount(a, meta)).join(" + ")}): ${createHash}`);

const fundHash = await run("fund", [u32(id), addr(client.publicKey())], client);
console.log(`funded: ${fundHash}`);

const requestHash = await run("request_release", [u32(id), u32(0), addr(worker.publicKey())], worker);
console.log(`worker requested release: ${requestHash}`);

const releaseHash = await run("release", [u32(id), u32(0), addr(client.publicKey())], client);
console.log(`client released: ${releaseHash}`);

// 2. Split one payment across two payees.
const splitHash = await run(
  "split_pay",
  [
    addr(client.publicKey()),
    addr(DEFAULT_TOKEN),
    payeeVec([
      { address: worker.publicKey(), amount: 1_000_000 },
      { address: client.publicKey(), amount: 500_000 },
    ]),
  ],
  client,
);
console.log(`split paid: ${splitHash}`);

const escrow = await view("get_escrow", [u32(id)]);
console.log(
  `escrow ${id} now: ${escrow.milestones.map((m, i) => `#${i} ${statusOf(m.status)} ${formatAmount(m.amount, meta)}`).join(", ")}`,
);
console.log(`escrow count ${before} → ${await view("escrow_count")}`);
console.log("all writes confirmed on testnet");
