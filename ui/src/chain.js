import {
  Account,
  Address,
  BASE_FEE,
  Contract,
  Networks,
  TransactionBuilder,
  nativeToScVal,
  scValToNative,
  xdr,
} from "@stellar/stellar-sdk";
import { rpc } from "@stellar/stellar-sdk";

// Testnet deployment of the Amana escrow contract. See STATE.md for the run
// behind these addresses.
export const CONTRACT_ID = "CCR2JQ36RK4U34RLUY37OKZRAWN4G3L6DV7BGWKYJFRPYEJ3BH76I5F2";
export const RPC_URL = "https://soroban-testnet.stellar.org";
export const NETWORK = Networks.TESTNET;
export const EXPLORER = "https://stellar.expert/explorer/testnet";
// Native XLM on testnet. Any Stellar asset works; this one needs no trustline.
export const DEFAULT_TOKEN = "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC";
// A real testnet account, used only as the simulation source for read calls.
export const READ_SOURCE = "GA6RPW3R664OQU26DO6I3Y3SVCFRS7L3KVGIE42EVELRXTGTV4DBHVVS";

export const server = new rpc.Server(RPC_URL, { allowHttp: false });
const contract = new Contract(CONTRACT_ID);

export const u32 = (n) => nativeToScVal(Number(n), { type: "u32" });
export const i128 = (n) => nativeToScVal(BigInt(n), { type: "i128" });
export const addr = (a) => new Address(a).toScVal();
export const i128Vec = (list) => xdr.ScVal.scvVec(list.map((n) => i128(n)));

export function payeeVec(pairs) {
  return xdr.ScVal.scvVec(
    pairs.map((p) =>
      xdr.ScVal.scvMap([
        new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("address"), val: addr(p.address) }),
        new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("amount"), val: i128(p.amount) }),
      ]),
    ),
  );
}

/** Soroban enums arrive as a string or a tagged object depending on the SDK. */
export const statusOf = (v) => (typeof v === "string" ? v : (v && (v.tag || v.name)) || String(v));

/** Read a contract view with no wallet and no signature. */
export async function view(fn, args = []) {
  const source = new Account(READ_SOURCE, "0");
  const tx = new TransactionBuilder(source, { fee: BASE_FEE, networkPassphrase: NETWORK })
    .addOperation(contract.call(fn, ...args))
    .setTimeout(30)
    .build();
  const sim = await server.simulateTransaction(tx);
  if (rpc.Api.isSimulationError(sim)) throw new Error(sim.error);
  return scValToNative(sim.result.retval);
}

/**
 * Build, sign, submit and confirm a contract call.
 * `sign` takes (xdr, { networkPassphrase, address }) and returns the signed XDR.
 * That is the only difference between the browser wallet and a keypair, so both
 * run this exact code.
 */
export async function invoke(fn, args, { sign, address, onHash }) {
  const account = await server.getAccount(address);
  let tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: NETWORK })
    .addOperation(contract.call(fn, ...args))
    .setTimeout(60)
    .build();
  tx = await server.prepareTransaction(tx);

  const signedXdr = await sign(tx.toXDR(), { networkPassphrase: NETWORK, address });
  const sent = await server.sendTransaction(TransactionBuilder.fromXDR(signedXdr, NETWORK));
  if (sent.status === "ERROR") throw new Error("رفضت الشبكة المعاملة.");
  if (onHash) onHash(sent.hash);

  for (let i = 0; i < 40; i += 1) {
    const res = await server.getTransaction(sent.hash);
    if (res.status === "SUCCESS") return sent.hash;
    if (res.status === "FAILED") throw new Error("فشلت المعاملة على الشبكة.");
    await new Promise((r) => setTimeout(r, 1500));
  }
  return sent.hash;
}

// ---- token metadata --------------------------------------------------------

const tokenCache = new Map();

/**
 * The unit a user reads next to an amount comes from the token itself, never
 * from a guess: the asset contract reports its own symbol and decimals.
 */
export async function tokenMeta(token) {
  if (tokenCache.has(token)) return tokenCache.get(token);
  const tokenContract = new Contract(token);
  const read = async (fn) => {
    const source = new Account(READ_SOURCE, "0");
    const tx = new TransactionBuilder(source, { fee: BASE_FEE, networkPassphrase: NETWORK })
      .addOperation(tokenContract.call(fn))
      .setTimeout(30)
      .build();
    const sim = await server.simulateTransaction(tx);
    if (rpc.Api.isSimulationError(sim)) throw new Error(sim.error);
    return scValToNative(sim.result.retval);
  };

  let meta;
  try {
    const [symbol, decimals] = await Promise.all([read("symbol"), read("decimals")]);
    // The native asset reports itself as "native"; its ticker is XLM.
    const ticker = String(symbol).toLowerCase() === "native" ? "XLM" : String(symbol);
    meta = { symbol: ticker, decimals: Number(decimals) };
  } catch (err) {
    meta = { symbol: `${token.slice(0, 4)}…${token.slice(-4)}`, decimals: 7 };
  }
  tokenCache.set(token, meta);
  return meta;
}

/** Format a token amount with its unit, e.g. 3000000 with 7 decimals → "3 XLM". */
export function formatAmount(value, meta) {
  const decimals = meta?.decimals ?? 7;
  const n = Number(value) / 10 ** decimals;
  const text = n.toLocaleString("en-EG", {
    minimumFractionDigits: 0,
    maximumFractionDigits: Math.min(decimals, 4),
  });
  // Isolate the number and its unit so right-to-left layout cannot reorder them.
  return meta ? `\u2066${text} ${meta.symbol}\u2069` : text;
}
