# Roofline — zincir üstü konut vadeli işlemleri (Solana devnet)

> **Denetlenmemiş — yalnızca devnet, gerçek para değil.** Bu bir iç denetimden geçti (`audit/AUDIT.md`), bağımsız profesyonel denetimden geçmedi. Mainnet'e deploy etmeyin.

Bir metropol konut endeksine (S&P CoreLogic Case-Shiller **New York**, FRED `NYXRSA`) bağlı süresiz (perpetual) piyasa. Order book yoktur; karşı taraf bir likidite havuzudur.

- **Short:** ev sahibi, bölgede fiyat düşüşüne karşı korunur.
- **Long:** ev için biriktiren kişi, henüz giremediği piyasanın fiyat hareketine maruz kalır.
- Teminat: projeye ait devnet test USDC'si (SPL Token, 6 ondalık, freeze authority yok).

**Canlı demo (devnet):** https://roofline-gold.vercel.app — Phantom/Solflare'ı devnet'e ayarlayın, sağ üstten test USDC alın. Denetlenmemiş, gerçek para değil.

## Mimari

```mermaid
flowchart LR
  FRED[(FRED NYXRSA<br/>aylık, ~2 ay gecikmeli)] --> P1[Yayıncı 1]
  FRED --> P2[Yayıncı 2]
  FRED --> P3[Yayıncı 3]
  P1 & P2 & P3 -->|submit / finalize<br/>2-of-3 medyan| O[roofline_oracle<br/>FeedState: value, period, status]
  O -->|OracleView: value, period, ts, status| M[roofline_perp<br/>Market · Position · LP vault]
  U[Trader / LP<br/>Phantom · Solflare] --> UI[app/ Next.js]
  UI -->|talimatlar| M
  UI -->|okuma| O
  UI -->|/api/faucet| F[Faucet<br/>mint authority sunucuda]
  F -->|mint_to| MINT[(Test USDC mint)]
  M --- V[(Vault + LP payı mint'i)]
```

- **`programs/roofline_oracle`** — M-of-N oracle: kayıtlı yayıncılar `submit`, herkes `finalize` çağırabilir; medyan, sapma filtresi, devre kesici, timelock'lu config değişimi.
- **`programs/roofline_perp`** — piyasa + LP vault. `mark = index × (1 + skew/skew_scale)`; funding skew'e orantılı hızla birikir. Oracle `Stale`/`Halted` iken yalnızca azaltma/kapatma. Ayrıntı: `CLAUDE.md` §5.
- **`publisher/`** — her yayıncı kendi API anahtarı ve keypair'iyle bağımsız çalışır.
- **`keeper/`** — tasfiye botu: açık pozisyonları tarar, bakım teminatının altına düşenler için `liquidate` çağırır ve keeper ödülünü (tasfiye ücretinin yarısı) alır. Göndermeden önce işlemi zincirdeki program mantığına karşı simüle eder; yalnızca başarılı olacaksa gönderir.
- **`app/`** — Next.js arayüzü (İşlem, Likidite, Oracle) + sunucu tarafı faucet.
- **`tests/`** (LiteSVM), **`trident-tests/`** (fuzz), **`audit/`** (AUDIT.md).

## Devnet adresleri

| Ne | Adres |
|---|---|
| `roofline_oracle` programı | `AVoNFULDAHZiAmpkz9RzkN4ELeeNZU2FoRLR1hBQRsrq` |
| `roofline_perp` programı | `8oTayAzX6HyDjVDkQZjsTCYSM7zJj2eJ3fF9reB9ue8i` |
| Oracle config (feed `NYXRSA4`) | `FQkdL9QceK2ukvBdRZChhEznrU6S7UexVTWvgjm3z1Cg` |
| Oracle feed | `HJAbQc9QmwwBPS1bbC23zeM14FhFxLPAxgSDtksp6wq1` |
| Test USDC mint | `7qVYzJBZP2BkowXMaLDRb7qqRD2AruzeSsfGSj5pHPQW` |
| Piyasa | `9nLiMacRE7yar2TUwg7sSC4JYa3ifLPHp51WcUauijzR` |
| Vault | `6iaXDJPCYQwTRwtknvFEsCgPSaX2qXCwjv9eVj1vbjX5` |
| Squads multisig (2-of-3) / vault (upgrade authority) | `Pc44JAFCbfX8ScWAkkjmaL3XhpD7nypQfQnQteABwyX` / `AzHKwxiaQuwQAK4Desa2SBfwVsv1S8RDxHrTo7XvFiW7` |
| LP payı mint'i | `AToRDNxNMww4rhQ8UWUDLHHV2b5m6eBsBNgFnKNAydaj` |

Tüm adresler `config/devnet.json` içindedir (sır içermez; arayüz kopyası `app/src/config/devnet.json`). Zincirdeki son dönem: **202609 = 351,779522**.

Piyasa varsayılanları: azami kaldıraç ≈3x (başlangıç teminatı %33, bakım %15), işlem ücreti %0,1, tasfiye ücreti %2 (yarısı tasfiyeyi yapana), taraf başına azami 2.000 endeks birimi OI, azami 1.000 birim skew, LP bekleme süresi 120 sn.

## Kurulum ve çalıştırma

Gereksinimler: Node 20+ (24 ile denendi), Phantom veya Solflare (devnet'e ayarlı, birkaç devnet SOL). Programları derlemek için WSL/Linux, Rust, Anchor 0.32.x, Solana 4.4.x araçları gerekir; **yalnızca arayüzü kullanmak için gerekmez** (programlar zaten devnette).

### 1. Arayüzü çalıştır (programlar devnette hazır)

```powershell
cd app
npm install
Copy-Item .env.local.example .env.local   # FAUCET_KEYPAIR_PATH'i doldurun (aşağıya bakın)
npm run dev                                # http://localhost:3000
```

- Faucet düğmesi çalışsın diye `FAUCET_KEYPAIR_PATH`, test mint'inin **mint authority** anahtarını göstermelidir. Bu anahtar yalnızca sunucuda (`/api/faucet`) okunur, istemciye gitmez ve repoda yoktur. Anahtara sahip değilseniz kendi mint'inizi ve piyasanızı kurun (bölüm 3). Faucet olmadan arayüz yine okuma modunda çalışır.
- **Test cüzdanı (isteğe bağlı, yalnızca geliştirme):** eklenti olmadan imza akışını denemek için `.env.local` içine `NEXT_PUBLIC_TEST_WALLET_SECRET=[...]` (geçici bir **devnet** anahtarı, JSON bayt dizisi) koyarsanız cüzdan listesinde "Test Cüzdan (devnet)" görünür. Değişken istemci paketine girer: gerçek anahtar ASLA koymayın.
- **Upgrade:** programların upgrade authority'si multisig vault'udur; yeni sürüm yüklemek için Squads proposal'ı (2 imza) gerekir.
- Genel devnet RPC'si sık 429 verir; sorun yaşarsanız `.env.local` içinde `NEXT_PUBLIC_RPC_URL` ile kendi devnet RPC'nizi verin (mainnet/testnet URL'leri reddedilir).

### 2. Testler

```powershell
npm install                       # kök: publisher + scriptler
npm run test:publisher            # 8 birim testi
```

Arayüz: `cd app && npm run lint && npm run typecheck && npm run test:golden` (`math.ts` ile Rust matematiğinin ortak test vektörleri). TCMB kaynağı (`INDEX_SOURCE=tcmb`, `TCMB_EVDS_API_KEY`, varsayılan seri `TP.KFE.TR10`) yalnızca sabit yanıtlarla test edildi, canlı EVDS'ye karşı denenmedi. Mainnet-benzeri derleme: oracle `--features production` (timelock ≥ 48 saat).

WSL'de (Rust): `CARGO_TARGET_DIR=$HOME/rl-target-main cargo test --workspace --lib`; `anchor build`; `cd tests && cargo test --test oracle --test perp`. Fuzz: `fuzz/README.md`. Statik: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo audit`. **`cargo update` çalıştırmayın**: `Cargo.lock` SBF araç zinciri için sabitlenmiştir.

### 3. Sıfırdan devnet kurulumu (kendi anahtarlarınızla)

1. `keys/` altına `deployer.json`, `admin.json`, `publisher-1..3.json` üretin (`keys/` gitignored; **asla commit etmeyin**). Deployer'a ~10 devnet SOL.
2. Programları **SBPF v3** olarak derleyin (devnet v0–v2 deploy'unu kapattı): Solana 4.4.x araç zinciri ile `cargo-build-sbf --arch v3 --manifest-path programs/<p>/Cargo.toml --sbf-out-dir target/deploy-v3`, sonra `solana program deploy ... --url devnet`. Genel RPC yavaşsa `--use-rpc` **kullanmayın** (TPU yolu çok daha hızlıdır).
3. `npx ts-node scripts/init-feed.ts` (feed), her yayıncı için `ENV_FILE=.env.publisherN npx ts-node publisher/src/index.ts` (FRED API anahtarı `.env.publisherN` içinde, gitignored; şablon `.env.example`).
4. `npx ts-node scripts/setup-devnet.ts` — test mint'i, piyasa ve ilk LP yatırımını (≥ 1 USDC) kurar; `config/devnet.json` ve `app/src/config/devnet.json` yazar.
5. Doğrulama: `npx ts-node scripts/show-feed.ts` ve uçtan uca duman testi: `./app/node_modules/.bin/tsx --tsconfig app/tsconfig.json scripts/e2e-devnet.ts` (geçici cüzdan üretir, faucet → teminat → short/long aç-kapat → teminat çek → LP yatır/çek akışını devnette dener).

### Keeper botu (tasfiye)
```powershell
npm run keeper -- --once --dry-run      # tek tarama, göndermeden raporla
npm run keeper                          # sürekli çalışır (POLL_INTERVAL_SECS, varsayılan 15 sn)
npm run test:keeper                     # sağlık matematiği + hata sınıflandırma testleri
```
Env: `SOLANA_RPC_URL`, `KEEPER_KEYPAIR_PATH` (varsayılan `keys/keeper.json`, yalnızca devnet SOL gerekir). `--aggressive` yerel süzgeci kapatıp her pozisyonu simüle eder. `scripts/keeper-demo-setup.ts` keeper cüzdanını ve ~3x long açık bir demo trader'ı hazırlar. **Sınır:** konut endeksi aylık güncellendiği için devnette tasfiye koşulu kendiliğinden oluşmaz; canlı "LIQUIDATED" çıktısı henüz devnette görülmedi. Zincir tarafındaki tasfiye mantığı LiteSVM testleriyle, keeper'ın tarama + simülasyon yolu ise devnette gerçek programa karşı doğrulandı.

## Güvenlik notları

- İç denetim bulguları `audit/AUDIT.md`: açık Critical/High yok. **F-03 devnette kapandı:** oracle config + market admin'i ve iki programın upgrade authority'si Squads v4 2-of-3 vault'una devredildi (`config/multisig.json`, kurulum `scripts/setup-multisig.ts`); ancak oracle/market `admin` anahtarı hâlâ tek ve mevcut tasarımda değiştirilemez, üç multisig üyesinin anahtarı da aynı makinededir. Mainnet öncesi zorunlu.
- Faucet mint authority anahtarı sunucu tarafındadır; faucet cüzdan başına 5 dk bekleme (kalıcı, `.faucet-state.json`) ve saatte 60 istek genel sınırı uygular; `x-forwarded-for` başlığına güvenilmez. Yalnızca test mint'ini basar. **Faucet yalnızca yerel/devnet demosu içindir; mint authority anahtarı olan bir sunucuya deploy edilmemelidir.**
- Endeks aylık yayınlanır; FRED'de görünüp zincire gelmeden önce eski fiyattan işlem açılabilir (F-02, kabul edilen yapısal risk).

Demo senaryosu: [`DEMO.md`](DEMO.md). İlerleme: [`PROGRESS.md`](PROGRESS.md).
