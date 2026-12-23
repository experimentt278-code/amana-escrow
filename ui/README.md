# Amana interface

Arabic-first (RTL) interface for the Amana escrow contract.

```bash
npm install
npm run build      # static bundle in dist/
npm run dev        # local dev server
npm run prove      # run the app's own transaction path against testnet with a keypair signer
```

`npm run prove` needs `CLIENT_SECRET` and `WORKER_SECRET` in the environment.
Reads need no wallet; writes sign through Freighter.
