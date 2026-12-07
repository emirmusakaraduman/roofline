// YALNIZCA geliştirme/test: NEXT_PUBLIC_TEST_WALLET_SECRET tanımlıysa, geçici bir devnet anahtarıyla imzalayan sahte cüzdan eklenir.
// Amaç, tarayıcı eklentisi olmadan arayüzün imza akışını uçtan uca denemek. Üretimde ve varsayılan kurulumda KAPALIDIR;
// gerçek bir anahtar ASLA buraya konmaz (değişken istemci paketine girer).
import {
  BaseMessageSignerWalletAdapter, WalletName, WalletReadyState, WalletNotConnectedError,
} from "@solana/wallet-adapter-base";
import { Keypair, PublicKey, Transaction, VersionedTransaction } from "@solana/web3.js";

export class TestWalletAdapter extends BaseMessageSignerWalletAdapter {
  name = "Test Cüzdan (devnet)" as WalletName;
  url = "https://localhost";
  icon = "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxNiIgaGVpZ2h0PSIxNiI+PHJlY3Qgd2lkdGg9IjE2IiBoZWlnaHQ9IjE2IiBmaWxsPSIjZjNiOTRlIi8+PC9zdmc+";
  supportedTransactionVersions = new Set(["legacy" as const]);
  readyState = WalletReadyState.Loadable;
  private kp: Keypair;
  private _connected = false;
  constructor(secretJson: string) {
    super();
    this.kp = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(secretJson)));
  }
  get publicKey(): PublicKey | null { return this._connected ? this.kp.publicKey : null; }
  get connecting() { return false; }
  get connected() { return this._connected; }
  async connect() { this._connected = true; this.emit("connect", this.kp.publicKey); }
  async disconnect() { this._connected = false; this.emit("disconnect"); }
  async signTransaction<T extends Transaction | VersionedTransaction>(tx: T): Promise<T> {
    if (!this._connected) throw new WalletNotConnectedError();
    if (tx instanceof Transaction) tx.partialSign(this.kp);
    else tx.sign([this.kp]);
    return tx;
  }
  async signMessage(m: Uint8Array): Promise<Uint8Array> { return m; }
}
