/**
 * Devnet Squads v4 multisig (2-of-3) kurulumu + program upgrade authority devri (audit F-03).
 *
 *   npx ts-node --transpile-only scripts/setup-multisig.ts create        # multisig'i oluşturur, config/multisig.json yazar
 *   npx ts-node --transpile-only scripts/setup-multisig.ts show          # adresleri/doğrulamayı yazdırır
 *
 * Üyeler: keys/admin.json, keys/deployer.json, keys/signer-3.json (yoksa üretilir; gitignored). Eşik 2, timelock 0.
 * Upgrade authority devri CLI ile yapılır (bkz. README): solana program set-upgrade-authority <PROGRAM> --new-upgrade-authority <VAULT>
 * NOT: oracle/market `admin` alanı mevcut tasarımda değiştirilemez (F-08); multisig'e yalnızca upgrade authority devredilir.
 */
import "dotenv/config";
import * as fs from "fs";
import * as path from "path";
import { Keypair, PublicKey } from "@solana/web3.js";
import * as multisig from "@sqds/multisig";
import { connectionFromEnv, loadKeypair } from "../publisher/src/env";

function ensure(p: string): Keypair {
  const abs = path.resolve(p);
  if (fs.existsSync(abs)) return loadKeypair(abs);
  const kp = Keypair.generate();
  fs.writeFileSync(abs, JSON.stringify(Array.from(kp.secretKey)), { mode: 0o600 });
  console.log("yeni anahtar üretildi:", abs);
  return kp;
}

async function main() {
  const cmd = process.argv[2] ?? "show";
  const conn = connectionFromEnv(process.env);
  const out = path.resolve("config/multisig.json");
  if (cmd === "create") {
    if (fs.existsSync(out)) throw new Error("config/multisig.json zaten var; yeniden oluşturulmaz");
    const deployer = loadKeypair("keys/deployer.json");
    const admin = loadKeypair("keys/admin.json");
    const s3 = ensure("keys/signer-3.json");
    const createKey = Keypair.generate(); // yalnızca PDA türetmek için (saklanmaz)
    const [multisigPda] = multisig.getMultisigPda({ createKey: createKey.publicKey });
    const [vaultPda] = multisig.getVaultPda({ multisigPda, index: 0 });
    const programConfigPda = multisig.getProgramConfigPda({})[0];
    const pc = await multisig.accounts.ProgramConfig.fromAccountAddress(conn, programConfigPda);
    const sig = await multisig.rpc.multisigCreateV2({
      connection: conn,
      createKey,
      creator: deployer,
      multisigPda,
      configAuthority: null, // otonom: üye/eşik değişimi de multisig onayı ister
      timeLock: 0,
      members: [admin, deployer, s3].map((k) => ({ key: k.publicKey, permissions: multisig.types.Permissions.all() })),
      threshold: 2,
      rentCollector: null,
      treasury: pc.treasury,
      sendOptions: { skipPreflight: false },
    });
    const info = { cluster: "devnet", multisig: multisigPda.toBase58(), vault: vaultPda.toBase58(), threshold: 2, members: [admin, deployer, s3].map((k) => k.publicKey.toBase58()), createTx: sig };
    fs.writeFileSync(out, JSON.stringify(info, null, 2) + "\n");
    console.log(info);
    return;
  }
  const info = JSON.parse(fs.readFileSync(out, "utf8"));
  const ms = await multisig.accounts.Multisig.fromAccountAddress(conn, new PublicKey(info.multisig));
  console.log({ multisig: info.multisig, vault: info.vault, threshold: ms.threshold, members: ms.members.map((m) => m.key.toBase58()), configAuthority: ms.configAuthority.toBase58() });
}
main().catch((e) => { console.error(e); process.exit(1); });
