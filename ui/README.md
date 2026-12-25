# Amana interface (واجهة أمانة)

The Arabic-first, right-to-left front end for the Amana escrow contract. Vite,
the Stellar JavaScript SDK, and Freighter for signing.

## Run it

```bash
npm install
npm run dev      # http://localhost:5173
```

Build a static copy:

```bash
npm run build    # writes dist/
```

## What it talks to

It reads the contract at
`CCR2JQ36RK4U34RLUY37OKZRAWN4G3L6DV7BGWKYJFRPYEJ3BH76I5F2` on Stellar testnet.
Reads need no wallet: the app simulates the call with the deployer account as
the source. Writes ask Freighter for a signature; with no extension present the
write path stops before signing and says so.

No secrets live in this directory. `scripts/prove-writes.mjs` takes the signing
keys from the environment (`CLIENT_SECRET`, `WORKER_SECRET`) and drives the same
`invoke()` path the browser uses, from the command line:

```bash
CLIENT_SECRET=... WORKER_SECRET=... npm run prove
```

Its transactions are listed in the main README.
