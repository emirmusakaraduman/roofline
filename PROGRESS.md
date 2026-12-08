# PROGRESS

## Güncel durum (2026-12-08, beşinci tur sonu)
- **Kodda:** F-05/R-04 (LP cooldown), `checked_sub`, `close_round`, `propose_param_change`, `production` özelliği (48 sa timelock), TCMB kaynağı, app lint, faucet sertleştirme, `math.ts` golden-vector testi. Detay: `audit/AUDIT.md` "Beşinci tur". Spec sapmaları (halted, update_pending, pause) gerekçeleriyle orada belgelidir.
- **Testler:** 8 oracle + 24 perp birim; 38 oracle + 16 perp + poc entegrasyon (LiteSVM); 11 publisher; golden-vector (app); clippy `-D warnings` temiz; `next build`, `tsc`, `eslint` temiz. Fuzz (Trident, yeni kodla) 630 sn koştu, panic/invariant ihlali yok (`audit/logs/fuzz.log`, `timeout` ile kesildi). Ham çıktılar `audit/logs/`. `cargo audit`: 1 geçişli bulgu (RUSTSEC-2026-0620, curve25519-dalek AVX-512; SBF'te kullanılmaz, kabul).
- **Devnet:** repodaki kodla AYNI (2026-12-08 yükseltildi). Programlar Squads ile yükseltildi (tx #13 oracle, #14 perp), yeni feed `NYXRSA4` + market kuruldu (adresler `config/devnet.json`, README), 202609 = 351.779522 kesinleşti, `e2e-devnet` GEÇTİ. Eski `NYXRSA`/`NYXRSA2`/`NYXRSA3` feed/marketleri yeni `OracleConfig`/`LpPosition` düzeniyle uyumsuz, kullanımdan kalktı; eski marketlerdeki tohum LP'ler (deployer'ın) bu yüzden çekilemeyebilir (devnet test parası).
- **Admin:** yeni feed/market admin'i Squads vault'udur (Faz 6'daki "tek anahtar" notu eski feed `NYXRSA`/`NYXRSA2` içindi). Üç üye anahtarı aynı makinede (demo).
- **Gerçekten kalanlar (karar/ortam gerektirir):** gerçek Phantom/Solflare ile elle deneme; bağımsız temiz oturum incelemesi ve bağımsız denetim firması (mainnet öncesi şart); ayrı sahipli multisig üyeleri; TCMB kaynağı canlı EVDS'ye karşı denenmedi.

## Canlıya alma (2026-12-08)
Arayüz Vercel'de: https://roofline-gold.vercel.app (proje `roofline`, kök dizin `app`). Faucet: mint authority anahtarı Vercel'de hassas ortam değişkeni `FAUCET_SECRET_KEY` (yalnızca sunucu; devnet test mint'i). Canlıda doğrulandı: 3 sayfa 200, faucet 1000 USDC bastı, tekrar istek 429. İstemci herkese açık devnet RPC'sini kullanır (özel anahtar bundle'a konmaz). Faucet sınırları sunucusuz ortamda örnek ömrü boyunca tutulur (best effort).

## Keeper botu (2026-12-08)
`keeper/`: açık pozisyonları (`Position` hesapları, market'e göre memcmp) tarar, yerel sağlık süzgecinden (equity ≤ 2× bakım) geçenler için `liquidate`'i zincirde simüle eder, yalnızca başarılı olacaksa gönderir ve ödülü ölçer. Oracle active değilse atlar; benign hatalar (NotLiquidatable, UpdatePending, ...) hata sayılmaz; hata durumunda üstel geri çekilme. Testler: 5 birim (`npm run test:keeper`). Devnette: gerçek programa karşı tarama + simülasyon doğrulandı (sağlıklı pozisyon `NotLiquidatable`, hesap bağlantıları doğru). **Doğrulanmadı:** canlı bir `LIQUIDATED` gönderimi, çünkü endeks aylık güncellenir ve devnette pozisyon kendiliğinden tasfiye edilebilir hale gelmez. Keeper yalnızca devnet RPC'sini kabul eder (`assertDevnet`).

## Faz 7 — README, mimari diyagram, demo (durum: TAMAM)

### Yapıldı
- `README.md`: ürün özeti, mermaid mimari diyagramı, devnet adresleri, kurulum (arayüz / testler / sıfırdan devnet kurulumu), güvenlik notları, "Denetlenmemiş — yalnızca devnet" uyarısı. `DEMO.md`: 2 dakikalık, zaman çizelgeli senaryo.

### Kaldı / bilinen sorunlar
- **Temiz kurulum denendi (2026-12-08):** repo, `node_modules/`, `target/`, `keys/`, `.env*` olmadan temiz bir klasöre kopyalandı; `cd app && npm install && next build` ve kökte `npm install && npm run test:publisher` (8/8) geçti. Faucet için mint authority anahtarı repoda olmadığından başkası kendi mint'ini kurmalı (README bölüm 3). Rust/Anchor derlemesi (WSL) temiz kopyada denenmedi.
- DEMO.md akışının arayüz kısmı (faucet → short aç → kapat → teminat çek → hesap kapat → LP yatır → bekleme → LP çek) aşağıda (Faz 6) test cüzdanıyla tarayıcıda koşturuldu; gerçek Phantom/Solflare ile denenmedi.

## Faz 6 — Arayüz (durum: TAMAM — devnette uçtan uca doğrulandı; yalnızca gerçek Phantom/Solflare eklentisiyle elle deneme yapılmadı)

### Devnet hazırlığı (yapıldı, 2026-12-08)
- `roofline_perp` SBPF v3 (Solana 4.4.1 araç zinciri, `target/deploy-v3/`) olarak derlenip devnete deploy edildi: `8oTayAzX6HyDjVDkQZjsTCYSM7zJj2eJ3fF9reB9ue8i`. Genel devnet RPC'si 429 verdiği için `write-buffer --use-rpc` saatlerce sürdü; `--use-rpc` olmadan (TPU) tamamlandı. Upgrade authority sonradan Squads multisig vault'una devredildi (aşağıda).
- `scripts/setup-devnet.ts`: test USDC mint'i (6 ondalık, SPL Token, freeze authority YOK), market (`initialize_market`, oracle admin'i imzaladı), tohum LP yatırımı (10.000 USDC, ≥1 USDC şartı F-01). Adresler `config/devnet.json` (+ `app/src/config/devnet.json`) — sır yok.
- **Mint authority kararı (güvenli seçenek):** mint authority ayrı bir anahtar (`keys/mint-authority.json`, gitignored); hiçbir programa devredilmedi. Faucet, bu anahtarı yalnızca **sunucuda** okuyan `/api/faucet` route'u (`FAUCET_KEYPAIR_PATH`); sabit 1.000 USDC, cüzdan ve IP başına 5 dk bekleme (bellek içi; sunucu yeniden başlayınca sıfırlanır). Anahtar istemciye veya loglara girmez. Faucet cüzdanı ~0,5 SOL ile fonlandı.
- Piyasa parametreleri (devnet demosu için benim seçimim): skew_scale 20.000 birim, max_oi 2.000, max_skew 1.000, min_size 0,01, funding hızı 0,05/gün², üst sınır %10/gün, ücret %0,1, tasfiye %2, LP rezervi %30, **LP cooldown 120 sn**.

### Arayüz (`/app`, Next.js 15 + wallet-adapter Phantom/Solflare)
- **İşlem:** iki senaryo kartı (short / long önerisi), istatistik şeridi (zincir endeksi, mark, funding/gün, OI, skew), FRED geçmişi + zincir değeri grafiği, emir formu (tahmini dolum, ücret, kaldıraç, tasfiye fiyatı; zincir kurallarının istemci önizlemesi), pozisyonum (K/Z, birikmiş funding, özkaynak, tasfiye yakınlığı, kapat, teminat çek/Maks, hesap kapat).
- **Likidite:** havuz değeri, pay fiyatı, net maruziyet/kullanım, rezerv; LP yatır/çek, cooldown sayacı. **Oracle:** yayıncılar, son dönem, gönderimler, durum, staleness göstergesi, eşik/timelock.
- Her sayfada üst şeritte "Denetlenmemiş — yalnızca devnet, gerçek para değil". Tüm metin Türkçe. `next build` ve `tsc --noEmit` temiz.

### Doğrulama (dürüst rapor)
- **Geçti (devnet, imzalı betik):** `scripts/e2e-devnet.ts`, arayüzün KULLANDIĞI aynı talimat kurucularıyla (`app/src/lib/chain.ts`): faucet (1.000 USDC) → init + teminat + short aç → kapat → teminat çek → hesap kapat → long aç/kapat/çek/kapat → LP yatır 100 USDC → cooldown içinde çekim **reddedildi** (beklenen) → 120 sn sonra LP çek (pay 0'a indi). Devnet'in genel RPC'si çalışma boyunca 429 verdi; işlemler yeniden denemelerle tamamlandı.
- **Geçti (tarayıcı, cüzdansız):** üç sayfa gerçek devnet verisiyle render oldu (endeks 351,78, havuz 10.002 USDC, oracle 2-of-3 kesinleşmiş), konsol hatası yok; `/api/faucet` curl ile denendi (mint, bekleme süresi 429, geçersiz adres 400).
- **Geçti (tarayıcıda, arayüz üzerinden, test cüzdanıyla):** `NEXT_PUBLIC_TEST_WALLET_SECRET` ile yalnızca geliştirmede etkinleşen geçici devnet anahtarlı cüzdan adaptörü (`app/src/lib/testWallet.ts`) eklendi; cüzdan seçicide Phantom/Solflare ile birlikte listelenir. Gerçek tıklamalarla: cüzdan bağla → **Test USDC al** (+1.000) → senaryo kartı (short, 300 USDC, ~2x) → **Short aç** (init+teminat+işlem tek işlemde; pozisyon 1,70 short, giriş 351,76, tasfiye 459,03) → **Pozisyonu kapat** → **Teminat çek (Maks)** → **Hesabı kapat** → Likidite: **yatır 50 USDC** (cooldown sayacı, çekim kilitli) → süre dolunca **Tümü → Likidite çek** (pay 0). Hepsinde "… tamamlandı" bildirimi ve zincir durumu doğrulandı.
- **Hâlâ yapılmadı:** gerçek Phantom/Solflare **eklentisiyle** elle imza (bu makinedeki tarayıcı bölmesinde eklenti yok). Test cüzdanı aynı wallet-adapter arayüzünü (`sendTransaction`) kullanır; eklentiye özgü onay penceresi test edilmedi.
- **Bulunan ve düzeltilen hatalar:** (1) genel devnet RPC'si 429 verdiği için arayüz eski durumu gösteriyordu (her turda ~13 çağrı); okuma tek `getMultipleAccounts` + `getBalance`'a indirildi, yenileme 15 sn ve sekme gizliyken durur; (2) wallet-adapter butonu hydration uyarısı veriyordu → yalnızca istemcide render; (3) üst çubuk dar ekranda taşıyordu → satır kırma; (4) kapalı pozisyonda "-0,0000" funding gösterimi. Hata düzeltmelerinden sonra `scripts/e2e-devnet.ts` yeniden koşturuldu ve geçti.

### Kaldı / bilinen sorunlar
- **F-03 KISMEN kapandı:** `scripts/setup-multisig.ts` ile devnette Squads v4 2-of-3 multisig kuruldu (`config/multisig.json`: multisig `Pc44JAFC…wyX`, vault `AzHKwxia…iW7`; üyeler admin, deployer, `keys/signer-3.json`; timelock 0). **İki programın upgrade authority'si bu vault'a devredildi** (CLI ile doğrulandı). **Açık:** oracle config ve market `admin` alanı hâlâ tek anahtar (`keys/admin.json`); oracle'da admin değiştirme talimatı yok (F-08), taşımak yeni feed + yeni market gerektirir. Üç üyenin anahtarı aynı makinede: gerçek yetki ayrımı yok. Artık program yükseltmek Squads proposal'ı ister. Mainnet'e dokunulmadı.
- Yayıncı-3 bu dönemde göndermedi (2-of-3 yeterli). Publisher `--loop` modu denendi (20 sn aralıkla, 70 sn: her turda FRED'den çekti, `already-finalized` gördü; yeni dönem akışı ise aylık veri yayınlanınca görülecek). Faucet hız sınırı bellek içi. Önizleme matematiği (`app/src/lib/math.ts`) programın TS portudur; zincirdeki sonuç esastır. Oracle sayfası yalnızca mevcut dönemin gönderimlerini gösterir. Grafik FRED CSV'sini sunucudan çeker (bilgi amaçlı; fiyat daima zincirden).
- Program kodu değiştirilmedi; `cargo test` yeniden koşulmadı (gerek yoktu). Devir sonrası ilk sefer: eski başarısız deploy buffer hesapları yoktu (hepsi kapalı).

---

## Faz 5 — İç güvenlik incelemesi (durum: TAMAM, ANCAK tam bağımsız değil — açık Critical/High yok; F-03 devnette kapandı, bkz. aşağıdaki güncellemeler)

- Kullanıcı incelemeyi kodu yazan oturumun yapmasına izin verdi (CLAUDE.md §7.6 ayrı temiz oturum ister). `audit/AUDIT.md` bunu açıkça belirtir; gerçek bağımsız ikinci tur (`audit/REVIEW_BRIEF.md`) mainnet öncesi zorunlu.
- Bulgular: 14 madde; **Critical 0, High 0**, Medium 4 (F-01 düzeltildi; F-02, F-04 kabul; F-03 sonradan devnette Squads 2-of-3 ile kapandı).
- **Düzeltme (F-01):** LP ilk yatırım ≥ 1 USDC (`MIN_FIRST_DEPOSIT`, `FirstDepositTooSmall`). Birim + entegrasyon testi güncellendi; 23 perp birim + 15 perp entegrasyon + oracle testleri yeşil, perp .so yeniden derlendi.
- Önerilen iyileştirmeler (uygulanmadı): oracle `period ≤ yyyymm(now)` üst sınırı (F-07); yayın gününde reduce-only penceresi (F-02).

## Faz 4 — Fuzz + statik araçlar (durum: TAMAM — 10 dk fuzz hatasız; clippy temiz; `cargo audit`: 1 geçişli bulgu, gerekçeyle kabul edildi)

### Yapıldı
- Trident 0.13.0-rc.4 harness'ı: `trident-tests/fuzz_0/test_fuzz.rs` (`fuzz/README.md` işaret eder). Gerçek `roofline_perp.so` binary'sine karşı çalışır; her iterasyonda rastgele (geçerli) piyasa parametreleriyle `initialize_market`, 4 kullanıcı, LP likiditesi ve teminat kurulur; oracle hesapları doğrudan yazılır.
- Akışlar: teminat yatır/çek, rastgele ve yüksek kaldıraçlı alım-satım, kapatma, tasfiye (yarısında önce oracle fiyatı pozisyon aleyhine itilir), funding settle, LP yatır/çek, oracle değer/durum/dönem değişimi (Active/Stale/Halted), zaman ileri sarma (60 sn–40 gün), pause aç/kapa.
- Her akıştan sonra değişmezler: **I1** vault bakiyesi == total_collateral + lp_assets; **I2** Σ pozisyon teminatı == total_collateral; **I3** long_oi/short_oi == pozisyon büyüklükleri toplamı; **I4** long_cost/short_cost == Σ|size|·entry; **I5** OI ≤ max_oi ve |skew| ≤ max_oi; **I6** program loglarında `panicked` yok; **I7** başarılı LP çekimi havuzun pro-rata payını aşmaz (LP'den teminatsız fon çekilemez).
- **Sonuç:** 630 sn, 327.985 iterasyon × 100 akış, hata/çökme yok (138.648 başarılı tasfiye dahil). Seed her çalıştırmada yazdırılır.
- Statik: `cargo clippy --workspace --all-targets -- -D warnings` temiz; `cargo test --workspace --lib` (6 oracle + 23 perp) yeşil; LiteSVM entegrasyon testleri (26 + 15) ve publisher testleri (8) Faz 1–3'te yeşil, kod değişmedi.

### Notlar / bilinen sorunlar
- **I5 düzeltmesi (harness hatası, program hatası değil):** ilk sürümde |skew| ≤ max_skew bekliyordum ve ihlal gördüm. `max_skew` yalnızca pozisyon büyüten işlemleri sınırlar (`engine.rs`); azaltma ve tasfiye karşı tarafı çıkardığında |skew| max_skew'i aşabilir. Bu bilinçli tasarım (çıkışlar her zaman mümkün olmalı). Sınır |skew| ≤ max_oi olarak değiştirildi; fiyat primi skew_scale ile sınırlı kalır. AUDIT.md'ye Info olarak girecek.
- **`cargo audit`:** RUSTSEC-2026-0620 (curve25519-dalek 4.1.3, AVX-512 backend aritmetik hatası) — yalnızca `anchor-spl → spl-token-2022 → solana-curve25519` geçişli bağımlılığı; düzeltme (≥5.1.0) Solana ekosistemiyle uyumsuz, kod bu yolu kullanmaz ve SBF'de AVX-512 backend'i yoktur. Kabul edildi (AUDIT.md'ye yazılacak). Uyarılar (unmaintained/unsound: bincode, libsecp256k1, rand 0.7.3) Solana SDK geçişli bağımlılıklarıdır.
- Trident'te tek harness ve LiteSVM'den farklı SVM kullanılıyor; imza doğrulaması kapalı olduğundan "yanlış imzacı" negatifleri fuzz yerine `tests/perp.rs`'te kalır.
- `trident fuzz run` yerine derlenmiş binary doğrudan çalıştırıldı (zaman aşımı kontrolü için); iterasyon sayısı `main`'de 10.000.000.

## Faz 3 — `roofline_perp` + LP vault (durum: TAMAM — 23 birim + 15 entegrasyon/negatif test yeşil, clippy `-D warnings` temiz; devnet'e deploy EDİLMEDİ)

### Yapıldı
- `programs/roofline_perp`: `math.rs` (saf sabit nokta, protokol lehine yuvarlama), `engine.rs` (ticaret, funding, teminat, tasfiye, LP payı; Anchor'dan bağımsız, birim testli), `state.rs`, `errors.rs`, `lib.rs` (talimatlar/hesap kısıtları).
- Talimatlar: `initialize_market`, `set_paused`, `init_position`, `close_position_account`, `deposit_collateral`, `withdraw_collateral`, `open_or_modify_position`, `close_position`, `liquidate`, `settle_funding`, `init_lp_position`, `lp_deposit`, `lp_withdraw`.
- Testler: `engine.rs`/`math.rs` (birim + 40×200 adımlık deterministik rastgele dizi, her adımda değişmezler) ve `tests/perp.rs` (LiteSVM). Tam akış: LP yatır → long/short aç → yeni oracle dönemi → funding → tasfiye (keeper ödülü) → kapat → teminat çek → hesap kapat → LP çek (vault'ta sıfır değer kalır).
- Negatif testler: başka kullanıcının pozisyonu, imzasız sahip, sahte oracle feed (sistem hesabı / başka feed'in config'i), sahte mint, sahte vault, market'i oracle admin'i dışında oluşturma/yeniden oluşturma, stale oracle (artırma yasak, azaltma/kapatma serbest), halted oracle (artırma ve tasfiye yasak), pause (tüm kullanıcı talimatları), kaldıraç/teminat çekme, OI/skew limitleri, sağlıklı/boş pozisyon tasfiyesi, dolu pozisyon hesabını kapatma, LP cooldown/rezerv/sıfır pay, vault'a bağış ile pay fiyatı şişirme.
- **Testlerin bulduğu gerçek hata (düzeltildi):** oracle Stale/Halted iken "yalnızca azaltma" kuralı, `|size|` artmadığı için eşit büyüklükte ters yöne geçişe (+1 → −1) izin veriyordu. Yön değiştirme artık "artırma" sayılır (Active oracle + başlangıç teminatı gerekir). Birim ve entegrasyon testi var.

### Tasarım kararları (belirsizlikte güvenli seçenek)
- **Muhasebe değişmezi:** `vault.amount == total_collateral + lp_assets` (iç sayaçlar; vault'a doğrudan transfer havuz değerini etkilemez). Gerçekleşmemiş PnL sayaçlara yazılmaz, `cost` toplamlarından (tam çarpımlar) hesaplanır.
- **Fiyat:** fill = index·(1 + (skew_önce+skew_sonra)/2/skew_scale); alıcıya yukarı, satıcıya aşağı yuvarlanır. `max_skew ≤ skew_scale/2` zorunlu (çarpan 0.5–1.5). Teminat/tasfiye endeks fiyatıyla (skew primi olmadan) değerlenir.
- **Funding:** hız tabanlı (Synthetix v2.1 tarzı), `rate` ve `index` i128; oracle Active değilken funding birikmez (boşluk atlanır).
- **Zarar sınırı:** kullanıcı zararı teminatıyla sınırlıdır; fazlası kötü borç olarak LP havuzunda kalır. Kâr ödemesi havuz bakiyesiyle sınırlıdır.
- **LP değerleme:** para yatırma kullanıcı kârını saymaz, çekme kullanıcı kârını düşer (LP aleyhine kayma yok); çekimde risk rezervi (`lp_reserve_bps` × net skew notional) ve per-LP cooldown.
- **Tasfiye:** yalnızca Active oracle'da; endeks fiyatından kapatır; ücretin yarısı keeper'a, yarısı havuza.
- **Pause:** tüm kullanıcı talimatlarını (çıkışlar dahil) durdurur; admin açana kadar kimse çıkamaz (güven varsayımı, AUDIT'te not edilecek).
- Market PDA'sı oracle config adresinden türetilir ve yalnızca oracle admin'i oluşturabilir (feed_id squatting yok). Teminat mint'i 6 ondalık ve freeze authority'siz olmalı.
- `init_position`/`init_lp_position` ayrı talimatlar (`init_if_needed` yasak).

### Bilinen sınırlar / Faz 5'e not
- **LP cooldown aşılabilir:** LP payları normal SPL token; paylar başka cüzdana transfer edilip o cüzdanın eski `LpPosition`'ı ile çekilebilir. Kesme listesindeki maddedir; gerekirse pay transferi kısıtlanmalı.
- Birikmiş ama henüz pozisyonlara yazılmamış funding LP değerlemesine dahil değil (küçük yanlış fiyatlama; funding her işlemde yazılır).
- Perp testleri oracle'ı doğrudan yazılmış hesaplarla simüle eder (gerçek oracle programıyla çapraz entegrasyon testi yok; hesap düzeni oracle'ın kendi testlerinde doğrulandı).
- LiteSVM testleri v0 binary'siyle koşar; devnet için v3 gerekir (Faz 2 notu). (Perp sonradan devnete deploy edildi — Faz 6.) Tek anahtarlı admin/upgrade authority notları Faz 2'deki gibi geçerli.
- Mark fiyatı ve funding için gerçek zamanlı fuzz (Trident) Faz 4'te.

### Çalıştırma
- WSL'de, hız için derleme çıktısı yerel diske: `CARGO_TARGET_DIR=$HOME/rl-target-main cargo test --workspace --lib`; `anchor build -p roofline_perp`; `cd tests && CARGO_TARGET_DIR=$HOME/rl-target-tests cargo test --test perp --test oracle`. (`/mnt/c` üzerindeki hedef dizini ~12 dk, yerel disk ~20 sn.)

---

## Faz 2 — Publisher + devnet deploy (durum: TAMAM — devnette gerçek FRED değeriyle kesinleşmiş dönem 202609 = 351.779522)

### Devnet durumu (2026-12-07)
- `roofline_oracle` program ID: `AVoNFULDAHZiAmpkz9RzkN4ELeeNZU2FoRLR1hBQRsrq` (SBPF v3, 275 KB).
- Feed `NYXRSA`: config `4NThoHXxmvwtxT9YucdippMB75KnKmM8bM63FPcNcB9c`, feed `3h4W1wJ9NMn1GhdmKbxqxGDt9FMKhaRrBucK3WHPaVUT`. 3 yayıncı, eşik 2, timelock 60 sn.
- Doğrulama: `npx ts-node scripts/show-feed.ts`. Akış: publisher-1 gönderdi (1/2), publisher-2 gönderip finalize etti, publisher-3 "already-finalized" gördü. Değer üç yayıncıda da FRED'den ayrı API anahtarıyla çekildi.

### Önemli: deploy için SBPF v3 gerekli (SIMD-0500)
- Devnet (Agave 4.5.0-rc.1) **v0/v1/v2 program deploy'unu kapattı** (SIMD-0500 aktif). Solana CLI 2.3.0 bunu tanımaz ve v3'ü istemci tarafında reddeder.
- **Deploy yolu:** `~/.local/share/solana/install/releases/4.4.1/solana-release/bin` PATH'e eklenerek (aktif sürüm 2.3.0 değiştirilmedi): `cargo-build-sbf --arch v3 --manifest-path programs/<p>/Cargo.toml --sbf-out-dir target/deploy-v3` sonra `solana program deploy ... --url devnet`.
- LiteSVM testleri (Faz 1) hâlâ v0 binary'siyle (`target/deploy/*.so`, CLI 2.3.0) çalışır; deploy edilen v3 binary'si ayrı (`target/deploy-v3/`). Aynı kaynak, farklı hedef. Devnet'te uçtan uca çalıştığı publisher akışıyla doğrulandı; LiteSVM v3 testi yapılmadı.
- `perp` için de aynı yöntem geçerli (Faz 3).

### Yapıldı
- `publisher/`: `fixed.ts` (ondalık → 1e6 sabit nokta, float yok; boş/NaN/negatif/üstel reddedilir), `source.ts` (FRED kaynağı; API anahtarı hata/log'a sızmaz; TCMB kesme listesinde), `env.ts` (devnet dışı RPC/cluster reddedilir), `oracle.ts` (open_round → submit → finalize akışı, idempotent), `index.ts` (`--loop` ile periyodik). 8 birim test yeşil, `tsc --noEmit` temiz.
- `scripts/init-feed.ts` (feed'i başlatır; admin imzalı).
- Anahtarlar `keys/` altında (gitignored): deployer, admin, publisher-1..3. `.env.publisher1..3` şablonları (yalnızca `FRED_API_KEY` boş).
- Solana CLI varsayılan RPC'si mainnet-beta; tüm komutlarda `--url devnet` açıkça verilir, kullanıcının mevcut `~/.config/solana/id.json` cüzdanı kullanılmaz.

### Kaldı / bilinen sorunlar (güvenlik açısından önemli)
- **[GÜNCEL: Faz 6'da kısmen çözüldü — upgrade authority Squads'a devredildi; config/market admin hâlâ tek anahtar.]** Eski not: Squads/2-of-3 multisig yapılmamıştı. Yeni dönemlerde `resume_feed` ve config değişimi bu tek anahtara bağlı.
- **[ÇÖZÜLDÜ — Faz 6]** Upgrade authority Squads vault'una devredildi.
- ~~Açık buffer hesabı~~ — 2026-12-08 kontrol: deployer'ın devnette açık buffer'ı yok.
- 3 FRED anahtarı ayrı ve `.env.publisher1..3` içinde (gitignored); `--loop` modu 2026-12-08'de test edildi (5 sn aralıkla 4 tur, `already-finalized` döner, çökme yok).
- Round hesapları (kira) kapatılmıyor; yeni dönemde yeni round açılır.

---

## Faz 1 — `roofline_oracle` (durum: TAMAM — 6 birim + 26 entegrasyon/negatif test yeşil, clippy `-D warnings` temiz)

### Yapıldı
- `programs/roofline_oracle`: `state.rs` (OracleConfig, FeedState, Round, `OracleView`, `FeedStatus`), `logic.rs` (median, sapma, devre kesici, dönem/yayıncı doğrulama; saf ve birim testli), `errors.rs`, `lib.rs` (talimatlar).
- Talimatlar: `initialize_feed`, `open_round`, `submit`, `finalize`, `propose_config_change`, `execute_config_change`, `cancel_config_change`, `resume_feed`.
- Testler: `programs/roofline_oracle/src/logic.rs` (Rust birim) ve `tests/oracle.rs` (LiteSVM, gerçek SBF binary'si). Negatif testler: yanlış imzacı, imzasız yayıncı, sahte feed hesabı, başka feed'in config'i, çift gönderim, eşik altı finalize, uyuşmayan değerler, çift finalize, eski dönem, geçersiz dönem/değer, yeniden init, timelock dolmadan execute, admin olmayan çağrı, çift öneri, geçersiz eşik.
- Çalıştırma: `anchor build -p roofline_oracle` sonra `cd tests && cargo test --test oracle` (WSL).

### Tasarım kararları (belirsizlikte güvenli seçenek)
- **`open_round` talimatı eklendi:** `init_if_needed` yasak olduğundan round hesabını kayıtlı bir yayıncı ayrıca açar (publisher servisi aynı işlemde `open_round` + `submit` paketleyebilir).
- **`resume_feed` eklendi:** devre kesici (Halted) yalnızca admin (multisig) onayıyla kalkar; sonraki sakin bir round Halted'ı kendiliğinden kaldırmaz.
- **Halted iken değer yine de yazılır** ama durum Halted kalır; perp zaten Halted'da yalnızca azaltma/kapatma yapar.
- **Eşik = katı çoğunluk** (`2*M > N`); 2-of-3 demo uyumlu, 1-of-3 reddedilir.
- **`Stale` durumu türetilir** (`FeedState::view`): hiç kesinleşmemiş veya `max_staleness_secs` aşılmış feed Stale okunur.
- **Config değişimi tam yayıncı listesi + eşik** değiştirir (ekleme/çıkarma birlikte); `timelock_secs >= 60` zorunlu (varsayılan 48 saat, demo 60 sn).
- **Kaldırılan yayıncının bekleyen gönderimi finalize'da sayılmaz.**
- Medyan çift sayıda iki ortanca değerin ortalaması (aşağı yuvarlanır).
- Feed PDA'sını ilk oluşturan admin'i belirler (feed_id squatting riski); `roofline_perp` market'i config adresine ve admin'ine bağlamalı (Faz 3).

### Ortam notları
- Test crate'i (`/tests`) ayrı bir workspace; SBF derlemesine dev bağımlılık sızmaz. `litesvm 0.7` (Solana 2.3 ailesi) gerekli; 0.6 `solana-account-info 2.2.1` sabitlediği için Anchor 0.32.3 ile derlenmez. `tests/Cargo.lock` ana `Cargo.lock`'tan başlatıldı.
- İlk test derlemesi `/mnt/c` üzerinde ~12-14 dk; sonraki koşular saniyeler.

### Kaldı / bilinen sorunlar
- `scripts/setup-multisig.ts` artık mevcut (Faz 6).
- Round hesapları kapatılmıyor (kira geri alınmıyor); gerekirse `close` eklenebilir.
- Dönem sınırı 1900–2200; `value <= 1e15` makul üst sınır (değiştirilebilir).

---

## Faz 0 — Repo iskeleti (durum: TAMAM — `anchor build` geçti, iki program için .so + IDL üretildi)

### Yapıldı
- Anchor workspace: `Cargo.toml` (`overflow-checks = true`), `Anchor.toml`, `programs/roofline_oracle`, `programs/roofline_perp` (placeholder `ping` talimatı; Faz 1 ve 3'te değiştirilecek).
- Dizinler: `publisher/`, `app/`, `tests/`, `fuzz/`, `audit/`, `scripts/`.
- `CLAUDE.md` (ana talimat), `.gitignore` (`.env`, `keys/`, `*-keypair.json` hariç tutuldu), `.env.example`.
- `scripts/create-test-mint.ts`: devnet test USDC mint'i (SPL Token, 6 decimals); devnet dışında çalışmayı reddeder. **Henüz çalıştırılmadı** (devnet airdrop gerekir; Faz 2/3 öncesi çalıştırılacak).
- Program ID'leri `target/deploy/*-keypair.json` ile üretildi; `Anchor.toml` ve `declare_id!` ile eşleşir.

### Ortam notları
- Derleme WSL Ubuntu'da yapılır (Anchor 0.32.1, Solana CLI 2.3.0, platform-tools v1.48 / rustc 1.84.1). Windows tarafında Anchor/Solana yok.
- Kaynak Windows klasöründe (`/mnt/c/...`), bu yüzden derleme yavaş (ilk derleme >10 dk).
- **Bağımlılık sabitleme:** SBF araç zinciri Cargo 1.84 kullanır; `edition2024` isteyen yeni crate'ler derlemeyi kırar. Çözüm: programlarda `rust-version = "1.84"`, `Cargo.lock` MSRV-uyumlu üretildi (`CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback cargo generate-lockfile`) ve `blake3` 1.8.2'ye indirildi. **`Cargo.lock` repoda tutulmalı; `cargo update` çalıştırılırsa bu sorun geri gelir.**

### Kaldı
- (Eski) Test mint ve `npm install` sonraki fazlarda tamamlandı.

### Bilinen sorunlar
- Yok.

## Üçüncü tur güvenlik incelemesi düzeltmeleri (2026-12-08, kod DEVNETE DEPLOY EDİLMEDİ)
- Temiz oturum incelemesi (AUDIT.md "üçüncü tur") N-01…N-08 buldu; N-01, N-02, N-03, N-04, N-07, N-08 kodda düzeltildi (oracle `submit` kilidi yeniler; kilitte işlem/teminat çekme/tasfiye reddi; havuz örtüsü %10; settle edilmemiş funding değerlemede; kapatmada ücret sınırı). Tüm testler ve clippy yeşil.
- **Kaldı:** N-05, N-06 (Low); Trident fuzz N-08 sonrası yeniden koşulmadı; `app/src/lib/math.ts` yeni havuz örtüsü/funding değerlemesini modellemiyor; **devnete yeniden deploy yok**: `Market` düzeni ve `submit` hesap meta'sı değişti → yeni market + program yükseltmesi (Squads 2-of-3 proposal) gerekir. Değişiklikler commit'lenmedi.

## Devnet yeniden deploy (2026-12-08)
Programlar Squads ile yükseltildi, yeni feed `NYXRSA3` + market kuruldu (adresler `config/devnet.json`, README), fuzz yeniden koşuldu (temiz), e2e duman testi geçti, `app/src/lib/math.ts` yeni kurallara uyduruldu. **Kalan:** N-05, N-06 (Low); gerçek Phantom/Solflare ile elle deneme; ayrı sahipli multisig üyeleri (mainnet); bağımsız yeniden doğrulama. Eski `NYXRSA`/`NYXRSA2` marketlerindeki tohum LP'ler deployer'a ait, cooldown sonrası çekilebilir.

## N-05 / N-06 kapandı (2026-12-08)
`open_round` yalnızca sonraki ayı açar; yeni `update_submission` ile yayıncı hatalı gönderimini düzeltir. Testler/clippy yeşil, oracle devnette yükseltildi. Bilinen kısıt: zincir birden fazla ay geride kalırsa aylar sırayla kesinleştirilmeli (publisher yalnızca kaynağın son ayını çeker; geçmiş ay doldurma yok).

## V-01 / V-02 kapandı (2026-12-08)
Kilit 7 gün, taze gönderim kuralı, `finalize` ay kuralı. Oracle (tx #9) ve perp (tx #11) devnette yükseltildi, e2e geçti. Kalan: V-03, V-04 (Low), V-07 (parametre doğrulaması), gerçek cüzdanla elle deneme, ayrı sahipli multisig, V-01 için bağımsız yeniden doğrulama. Not: tampon kirası Squads vault'unda birikir; `scripts/vault-transfer.ts` ile deployer'a geri aktarılır.

## V-03 / V-04 / V-07 kodda kapandı (2026-12-08) — DEVNETE DEPLOY EDİLMEDİ
Örtü %20, `skip_period`, `max_oi*2<=skew_scale`; tüm testler, clippy ve fuzz yeşil. **Bekleyen:** oracle + perp devnet yükseltmesi (devnet RPC `write-buffer`'ta "Max retries exceeded" verdi; tekrar denenecek), ardından `e2e-devnet`. Devnette hâlâ V-01/V-02 sürümü çalışıyor.

## Devnet yükseltmesi (2026-12-08, TAMAMLANDI)
SBPF v3 derlendi; `ProgramData` 10240 B genişletildi; oracle/perp buffer'ları özel Helius devnet RPC'siyle `write-buffer --use-rpc` yazıldı (herkese açık RPC ve TPU yolu "Max retries exceeded" veriyordu); buffer yetkisi vault'a verilip Squads ile yükseltildi (oracle tx #13, perp tx #14; #14 ikinci onay/execute'u elle tamamlandı). Yeni feed `NYXRSA4` (admin = vault, tx #15), yayıncılar 202609'u kesinleştirdi, market (tx #16) + 10.000 USDC tohum LP, `e2e-devnet` geçti. RPC adresi `.env.rpc` içinde (gitignored, repoda yok). Not: tampon kirası vault'ta birikir (`scripts/vault-transfer.ts`).
