# Roofline — İç güvenlik denetimi (AUDIT.md)

> **Denetlenmemiş — yalnızca devnet.** Bu bir **iç denetimdir**; bağımsız profesyonel denetimin yerini tutmaz.
> Mainnet öncesi bağımsız denetim firması şarttır.

## Bağımsızlık beyanı (önemli)

CLAUDE.md §7.6 incelemenin kodu yazan oturumdan **ayrı, temiz bir oturumda** yapılmasını ister.
Kullanıcı bu incelemeyi **kodu yazan oturumun yapmasına izin verdi**. Bu yüzden bu belge **tam bağımsız
değildir**: aynı model, aynı varsayımlarla yazılan kodu tekrar okudu. Bu risk azaltmak için:
kod `PROGRESS.md` okunmadan, yalnızca kaynak üzerinden satır satır yeniden okundu ve §7.6 kontrol listesi
uygulandı; ancak "yazarın kör noktası" riski kalır. `audit/REVIEW_BRIEF.md` hâlâ geçerlidir ve gerçek
bağımsız ikinci bir tur (temiz oturum) mainnet öncesi **zorunlu** kalır. Aşağıdaki "Açık Critical/High yok"
sonucu bu sınırlamayla birlikte okunmalıdır.

## Kapsam ve yöntem

- Kapsam: `programs/roofline_oracle`, `programs/roofline_perp`, `publisher/` (yüzeysel). Commit/sürüm: çalışma ağacı, 2026-12-07.
- Yöntem: elle satır satır inceleme (kontrol listesi: signer/owner, PDA, tip karışıklığı, aritmetik, yuvarlama,
  oracle manipülasyonu, tasfiye kenar durumları, CPI, hesap kapatma, pause/yetki, vault bağışı, LP, ekonomik saldırılar);
  Faz 1–4 testleri (6 oracle birim + 26 oracle entegrasyon, 23 perp birim + 15 perp entegrasyon, 8 publisher);
  10 dk Trident fuzz (327.985 iterasyon × 100 akış, 7 değişmez); `cargo clippy -D warnings`; `cargo audit`.
- `/security-review` komutu bu oturumda çalıştırılmadı (dal/diff tabanlı; repo git deposu değil).
- Kapsam dışı: `app/` (Faz 6, bu denetimden sonra yazıldı, incelenmedi), Squads/multisig kurulumu, mainnet.

## Özet

| ID | Önem | Başlık | Dosya:satır | Durum | Düzeltme |
|---|---|---|---|---|---|
| F-01 | Medium | LP ilk yatırımcı pay şişirme (1 atom ilk yatırım + yuvarlama) | `programs/roofline_perp/src/engine.rs:363-372` | **Fixed** | `MIN_FIRST_DEPOSIT` (1 USDC), `FirstDepositTooSmall`; birim + entegrasyon testi |
| F-02 | Medium | Oracle gecikmesi: aylık endeks FRED'de herkese açık olduktan sonra zincire gelene kadar eski fiyattan işlem (latency arbitrajı) | `engine.rs:144-245`, oracle tasarımı | Accepted (tasarım) | Skew primi, OI/skew limitleri, LP rezervi, circuit breaker; yayıncılar yayın günü hızlı göndermeli |
| F-03 | Medium | Tek anahtarlı admin; upgrade authority deployer'da (merkezi risk) | `Anchor.toml`, devnet durumu | **Fixed (devnet)** (2026-12-08) | Upgrade authority iki program için Squads v4 2-of-3 vault'una devredildi (`config/multisig.json`, `scripts/setup-multisig.ts`). Oracle/market `admin` hâlâ tek anahtar (F-08: değiştirilemez) |
| F-04 | Medium | Pause çıkışları da (teminat çekme, kapatma, LP çekimi) durdurur | `lib.rs:94,118,139,175,180,249,290` | Accepted (CLAUDE.md §9: pause sırasında işlem yok) | Admin multisig'e bağlı; Faz 7'de belgelenecek |
| F-05 | Low | LP payı transfer edilebilir: cooldown ikinci cüzdana pay göndererek atlatılabilir | `lib.rs:289-300` | **Fixed (kodda, 2026-12-08)** | `LpPosition.shares` eklendi; çekim bu alanla sınırlı (`InsufficientShares`), pay transferi cooldown'u atlatmaz. Test: `neg_lp_cooldown_cannot_be_bypassed_by_transferring_lp_tokens`, `poc_lp_cooldown_bypass_via_share_transfer` (artık reddi doğrular). Devnete deploy EDİLMEDİ |
| F-06 | Low | Tahakkuk etmiş ama settle edilmemiş funding LP değerlemesinde yok | `engine.rs:354-358` | Accepted | `settle_funding` herkese açık; keeper çağırır |
| F-07 | Low | Oracle `period` üst sınırı yok (yalnızca ≤ 2200): M yayıncının hatalı/gelecek dönemi kesinleştirmesi feed'i kilitler (monoton `period`) | `oracle lib.rs:80,97,119`, `logic.rs:40` | Accepted / önerilen iyileştirme | Zincirde `period ≤ yyyymm(now)` kontrolü eklenebilir; admin `reset` yok |
| F-08 | Low | `Market.admin` oluşturma anında oracle admin'inden kopyalanır; oracle admin'i değişirse pause yetkisi eski anahtarda kalır | `lib.rs:59` | Accepted | Oracle admin değişimi mevcut tasarımda yok |
| F-09 | Info | `max_skew` yalnızca artıran işlemleri sınırlar; azaltma/tasfiye |skew|'i `max_skew` üstüne çıkarabilir (üst sınır `max_oi`) | `engine.rs:174-177` | Accepted (bilinçli: çıkışlar hep mümkün) | Fuzz I5 `max_oi` ile doğrulanır |
| F-10 | Info | Trader kârı havuz bakiyesiyle sınırlı (`apply_cash`); fazlası ödenmez | `engine.rs:51-56` | Accepted | Havuz iflası = kâr kırpılır, LP zararı sınırlı |
| F-11 | Info | `feed_id` ilk gelen alır (herkes `initialize_feed` çağırabilir); sahte feed ile market yalnızca o feed'in admin'i oluşturabilir | `oracle lib.rs:215-230`, `perp lib.rs:368` | Accepted | Arayüz oracle config adresini sabitlemeli |
| F-12 | Info | `resume_feed` timelock'suz (tek admin imzası); round hesapları kapatılmıyor (kira kilitli) | `oracle lib.rs:205` | **Kısmen düzeltildi (kodda)** | Round kirası için `close_round` eklendi (kesinleşmiş round, kayıtlı yayıncı; kapatılan dönem yeniden açılamaz: `close_round` testi). `resume_feed` timelock'suz kalır: admin Squads vault'u olmalı, Squads timelock'u mainnet'te sıfırdan büyük ayarlanmalı |
| F-13 | Info | `cargo audit` RUSTSEC-2026-0620 (curve25519-dalek 4.1.3, AVX-512) — `anchor-spl → spl-token-2022` geçişli, kod yolu kullanılmıyor, SBF'de yok; 3 unmaintained/unsound uyarı Solana SDK geçişli | `Cargo.lock` | Accepted | Anchor/Solana sürüm yükseltmesinde izle |
| F-14 | Info | Toplam LP payı çekilince `lp_assets` artığı (yuvarlama/trader kaybı) bir sonraki ilk yatırımcıya geçer | `engine.rs:363-372` | Accepted | Küçük tutar |

**Açık Critical: 0 · Açık High: 0 · Açık Medium: 0 (F-03 devnette kapandı; mainnet'te ayrı sahipli üyeler şart) · Kabul edilen Medium: 2 (F-02, F-04).**

## Ayrıntılar

### F-01 — LP ilk yatırımcı pay şişirme (Medium, düzeltildi)
İlk yatırımda pay = yatırılan atom sayısı (1:1). Saldırgan 1 atom yatırır (1 pay), sonra havuz değerini
gerçek işlem kazancıyla (örn. ikinci hesabıyla kaybederek ve kendi payına yazdırarak, ya da fee/funding ile) şişirirse,
sonraki yatırımcının payı `floor(A·1/V)` olarak yuvarlanır ve yatırımcı değerinin büyük kısmını kaybedebilir.
Vault'a doğrudan bağış etkisizdir (iç sayaç kullanılır; test `lp_share_price_cannot_be_inflated_by_donating_to_the_vault`).
**Düzeltme:** ilk yatırım ≥ 1_000_000 atom (1 USDC) olmalı; böylece yuvarlama kaybı havuzun ≤ 1e-6'sı olur.
Testler: `engine::tests::lp_shares_first_deposit_then_proportional_and_round_down`, entegrasyon testinde
dust ilk yatırım `FirstDepositTooSmall` ile reddedilir.

### F-02 — Oracle gecikmesi / latency arbitrajı (Medium, kabul)
Endeks aylık yayınlanır; FRED'de görünür görünmez herkes yeni değeri bilir, ancak zincirdeki değer yayıncı
çoğunluğu `finalize` edene kadar eskidir. Bu aralıkta Active oracle ile eski fiyattan pozisyon açılıp yeni
dönem kesinleşince kâr alınabilir. Azaltıcılar: aylık değişim tipik olarak küçüktür, `max_period_change_bps`
(%5) üstü hareketler devre kesiciyle durur, skew primi/`max_oi`/`max_skew`/LP rezervi kaybı sınırlar,
her işlemde %0,1 ücret. **Kalan risk gerçektir** ve konut endeksi gibi gecikmeli bir referansta yapısaldır;
mainnet'te yayın penceresi öncesi OI kısıtlama/pozisyon kilidi (ör. yayın gününde reduce-only) değerlendirilmelidir.

### F-03 — Admin / upgrade authority merkezileşmesi (Medium, kısmen düzeltildi)
Devnette `roofline_oracle` ve `roofline_perp` upgrade authority'si 2026-12-08'de Squads v4 multisig vault'una (`AzHKwxiaQuwQAK4Desa2SBfwVsv1S8RDxHrTo7XvFiW7`, 2-of-3, timelock 0) devredildi; devir CLI ile doğrulandı. **Açık kalan:** oracle config `admin` (resume_feed, config değişimi) ve market `admin` (set_paused) hâlâ tek anahtar `keys/admin.json`; mevcut tasarımda admin alanı değiştirilemez (F-08), yani multisig'e taşımak yeni feed + yeni market (yeniden deploy/başlatma) gerektirir. Ayrıca üç multisig üyesinin anahtarı da aynı makinede durur: gerçek ayrışma yok, mainnet'te ayrı sahipler şart.
### F-04 — Pause kapsamı (Medium, kabul)
`set_paused(true)` tüm kullanıcı talimatlarını (çıkışlar dahil) engeller; kötü niyetli/ele geçirilmiş admin fonları
kilitleyebilir (çalamaz). Çalışma kuralı gereği kabul; admin'in multisig olması şartıyla.

### Pozitif doğrulamalar (olumsuz bulgu çıkmayanlar)
- **Hesap doğrulama:** her talimatta `Signer`, `seeds`+saklı `bump`, `has_one` (market, owner, oracle_config, oracle_feed),
  `token::mint`/`token::authority`, `address = market.vault`, `Program<Token>`; oracle hesapları `Account<>` ile
  program sahibi + discriminator kontrollü, `oracle_feed.config == oracle_config` ve `market.oracle_*` bağlı.
  `UncheckedAccount` yok. `init_if_needed` yok. Token-2022 mint reddedilir.
- **Yeniden başlatma / kapatma:** `init` PDA'ları tekrar oluşturulamaz; `close = owner` yalnızca boş pozisyonda ve sahibine.
- **CPI:** yalnızca SPL Token (`Program<Token>`) ve sistem programı; keyfi CPI yok; PDA imzası sabit seed'lerle.
- **Aritmetik:** `checked_*`/`i128`; `overflow-checks = true`; `unwrap()` yok (program kodunda); fuzz'da panik yok;
  yuvarlama protokol lehine (testli).
- **Muhasebe:** `vault == total_collateral + lp_assets` fuzz'da her akıştan sonra doğrulandı (327 bin iterasyon).
- **Oracle:** `submit` yalnızca kayıtlı yayıncı, dönemde bir kez, `period > feed.period`; `finalize` medyan + sapma
  eleme + eşik; devre kesici; `Stale` zamandan türetilir; config değişimi timelock'lu, eşik katı çoğunluk.
- **Sign flip / reduce-only:** Faz 3'te testle bulunup düzeltilmiş hata (flip = artırma) doğrulandı.

### Sınırlamalar
Bu inceleme resmi doğrulama (formal verification) değildir; Solana runtime/Anchor/SPL bağımlılıkları kapsam dışıdır;
publisher yalnızca yüzeysel okundu (sırlar `.env`'de ve gitignore'da; değerler doğrulanıyor, NaN/negatif reddediliyor).


### F-03 güncelleme (2026-12-08, devam)
Yeni feed `NYXRSA2` ve yeni market, `admin` = Squads vault (`AzHKwxiaQuwQAK4Desa2SBfwVsv1S8RDxHrTo7XvFiW7`) olacak şekilde kuruldu (`scripts/migrate-admin-multisig.ts`; `initialize_feed` ve `initialize_market` Squads vault transaction'ı olarak 2 onayla yürütüldü). Oracle config ve market `admin` artık tek anahtar değil. Eski feed `NYXRSA` + market (`22B3NxgwVCYXZB9X7MoYhaz1NBywD289Rwc9QMCTmfV7`) kullanımdan kaldırıldı (config'te `deprecated`). Kalan: üç üyenin anahtarı aynı makinede; mainnet'te ayrı sahipler şart.


---

# Bağımsız ikinci tur (temiz oturum) — 2026-12-08

> Bu bölüm, kodu yazmayan ayrı bir oturum tarafından yazıldı. Önce `CLAUDE.md` §4–§7 ve `REVIEW_BRIEF.md`,
> sonra tüm program/publisher kaynağı okundu; `AUDIT.md` ve `PROGRESS.md` **kod incelemesi bittikten sonra** açıldı.
> Program kodunda **hiçbir değişiklik yapılmadı**; yalnızca bulgu + önerilen çözüm + PoC testleri (`tests/poc_oracle.rs`, `tests/poc_perp.rs`).
> `/security-review` çalıştırılamadı (dizin git deposu değil); elle satır satır inceleme yapıldı.
> Çalıştırma: `cd tests && CARGO_TARGET_DIR=$HOME/rl-target-tests cargo test --test poc_oracle --test poc_perp -- --nocapture --test-threads=1` (7 PoC, hepsi geçer; geçmesi = açığın kanıtlanması).
> Bu bir iç denetimdir, bağımsız profesyonel denetimin yerini tutmaz.

**Sonuç: bu turda 2 yeni/yükseltilmiş High açıldı → yukarıdaki "Açık High: 0" artık geçerli değil; CLAUDE.md §7.7 gereği düzeltilene kadar demo yapılmaz.**

| ID | Önem | Başlık | Dosya:satır | Durum | PoC | Düzeltme |
|---|---|---|---|---|---|---|
| R-01 | **High** | `Halted` feed azaltma/kapatmayı hâlâ şüpheli fiyattan fiyatlar (devre kesici çıkış yolunda delik) | `perp lib.rs:341-348`, `engine.rs:144-165`, `oracle lib.rs:141-149` | Open | `poc_halted_feed_still_prices_close` | — |
| R-02 | **High** (F-02'yi yükseltir) | Oracle güncellemesi tek işlemde atomik front-run: yeni değer `Round` hesabında herkese açık + `finalize` izinsiz → [aç, finalize, kapat] risksiz kâr | `oracle lib.rs:112-162`, `perp engine.rs:144-245` | Open | `poc_atomic_oracle_update_frontrun` | — |
| R-03 | Medium | Devre kesici zamana değil `finalize` sayısına bağlı: `period` saatle bağlanmamış, M yayıncı aynı slotta <%5 adımlarla değeri sınırsız yürütebilir | `oracle lib.rs:80,97,119,141-143`, `logic.rs:40` | Open | `poc_breaker_bypass_by_rapid_periods` | — |
| R-04 | Low | LP cooldown pay transferiyle atlanır (F-05'in kanıtı); R-02 ile birleşince LP tarafı da sandviçlenir | `perp lib.rs:289-300` | **Fixed (kodda, 2026-12-08)** — bkz. F-05 | `poc_lp_cooldown_bypass_via_share_transfer` | — |
| R-05 | Low | `pause` tasfiyeyi de durdurur → kötü borç birikir (F-04'ün kanıtı + tasfiye boyutu) | `perp lib.rs:188` | Open (F-04 kabulüne ek) | `poc_pause_locks_all_exits` | — |
| R-06 | Low (şüphe) | `validate_params` `max_oi`'yi `skew_scale`'e bağlamıyor; azaltmalarla |skew| ≫ `skew_scale/2` olursa `fill_price` `num ≤ 0` ile `MathOverflow` döner → bazı pozisyonlar kapatılamaz | `engine.rs:22-45`, `math.rs:50-64` | Şüphe (PoC yazılmadı) | — | — |
| R-07 | Low (şüphe) | Funding "gap atlama" yalnızca halted/stale iken biri sync çağırırsa olur; çağrılmazsa tüm boşluk için güncel skew/fiyatla funding birikir | `perp lib.rs:20-28`, `engine.rs:69-90` | Şüphe | — | — |
| R-08 | Low | Publisher `assertDevnet`: küme `SOLANA_CLUSTER` ile kendi beyanı; RPC kontrolü yalnızca "mainnet/testnet" alt dizgesi (ör. özel mainnet RPC URL'si geçer) | `publisher/src/env.ts:6-12` | Open | — | — |
| R-09 | Info | Tüm yayıncılar tek kaynak (FRED) kullanır: M-of-N anahtar yedekliliği sağlar, veri yedekliliği sağlamaz (ortak mod hatası → R-01) | `publisher/src/source.ts`, `index.ts` | Open | — | — |
| R-10 | Info | Yayıncı, göndermeden önce zincirdeki son değerle sapma kontrolü yapmıyor; kaynak glitch'i devre kesiciyi tetikler | `publisher/src/oracle.ts:40-88` | Open | — | — |
| R-11 | Info | Kullanıcı kendi pozisyonunu tasfiye eşiğinde kendisi kapatarak tasfiye ücretinden kaçınır; keeper teşviki zayıflar | `engine.rs:219-242` vs `311-329` | Şüphe (mantıksal, PoC yok) | — | — |
| R-12 | Info | `MIN_TIMELOCK_SECS = 60`: prod'da 48 saat zorlayan bir alt sınır yok (feed başına kurucu seçer); `resume_feed` timelock'suz (F-12) | `oracle logic.rs:9` | **Kısmen düzeltildi (kodda)** | `production` cargo özelliği 48 saat alt sınırı zorlar; devnet yapısı 60 sn kalır. `max_*` parametreleri artık `propose_param_change` ile timelock'lu (`param_change_is_timelocked_and_validated`) | — |
| R-13 | Info | **Çürütülen hipotez:** "trader kârı havuzu 0'a çekerse LP yatırımı kalıcı `PoolEmpty` ile kilitlenir" — çürütüldü: ücret ödemeden sonra eklenir, `lp_assets` ~fee kalır, yatırım başarılı (çok seyreltilmiş pay fiyatıyla) | `engine.rs:223-227,372-373` | Kapalı | `poc_pool_empty_bricks_lp_deposits` (artık beklenen davranışı doğrular) | — |

## R-01 — Halted feed azaltmayı şüpheli fiyattan işler (High)
`finalize`, devre kesici tetiklense bile `feed.value`'yu yeni (şüpheli) değerle **üzerine yazar** ve yalnızca `status = Halted` yapar (`oracle lib.rs:146-149`). Perp tarafında `Halted` yeni pozisyon/artırmayı engeller, ancak `trade()` azaltma ve kapatmayı **aynı şüpheli `view.value`** ile fiyatlar (`lib.rs:341-348`, `engine.rs:161-179`; yazar varsayımı 2). Tasfiye, LP çekimi ve teminat çekimi (açık pozisyonla) `Active` ister, ama kapatma + (pozisyon yoksa) teminat çekme serbesttir.
**Senaryo:** (a) M yayıncının ele geçirilmesi veya (b) tüm yayıncıların aynı hatalı FRED verisini çekmesi (R-09) değeri %5 üzeri oynatır → feed Halted; hesabı önceden long açık saldırgan/bot aynı slotta `close_position` ile şüpheli yüksek fiyattan kâr alır. PoC: 5 birim long, değer +%50 Halted → kapatma başarılı, havuz ~872 USDC kaybeder (başlangıç havuzu ~10.000 USDC, pozisyon 5 birim).
**Etki:** devre kesicinin amacı (şüpheli değere karşı LP koruması) çıkış yolunda boşa düşer; LP fonları kayıp.
**Öneri:** Halted iken kapatma da engellensin ya da (tercihen) `finalize` tetiklenen değeri `feed.value`'ya yazmasın, `pending_value` olarak tutsun; yalnızca admin `resume_feed` onayıyla aktifleşsin ve Halted süresince azaltmalar son **Active** değerle (ör. `last_good_value`) fiyatlansın. Fiyat uygulanamıyorsa Halted'de yalnızca `withdraw` (pozisyonsuz) izin verilsin.

## R-02 — Atomik oracle front-run (High; F-02 "kabul" kararı bu PoC ile yetersiz)
Önceki F-02 gecikmeyi "FRED'de görününce eski fiyattan işlem" olarak ele aldı ve skew primi/%0,1 ücret ile sınırlı saydı. İki ek gerçek: (1) yeni değer, `finalize`'dan önce `Round.values` içinde zincirde **herkese açık** (M gönderimden sonra medyan kesin); (2) `finalize` izinsiz olduğundan saldırgan **aynı işlemde** `[long aç, finalize, kapat]` yapar: zamansal risk sıfır, FRED penceresi/yayın gecikmesine bile gerek yok. PoC: +%3 güncelleme, 2000 USDC teminat, 5 birim → tek işlemde **+48,9 USDC (+%2,4)**; fiyat farkı ücret + skew primini aşan her güncellemede LP sıfır risk ile zarar eder. Sınırlı tek tek etki ama her dönem tekrarlanır ve skew limiti içinde `max_oi`'ye ölçeklenir.
**Öneri:** (a) Oracle `finalize` ile aynı slotta (veya N slot) `trade`/`lp_*` engellensin: `FeedState`'e `published_slot` ekle, perp `slot > published_slot + K` ister; (b) ya da güncelleme anında tüm işlemlere "oracle-delay" ücreti/ek prim (Δ-bağımlı); (c) yayın gününde reduce-only (F-02 notu) tek başına yetersiz—atomik yol kapatılmalı; (d) `Round.values` gizlenemez, bu yüzden commit-reveal (hash gönder, sonra aç) düşünülebilir.

## R-03 — Devre kesici atlatma / `period` saatten bağımsız (Medium)
`finalize` yalnızca `period > feed.period` ister; kesici tek adımın %5 sınırına bakar. PoC: 12 ardışık "dönem", her biri +%4,9, aynı zaman damgası, durum her seferinde `Active`: 300,0 → 532,6 (×1,78). Sınırsız dönem için `valid_period` 2200'e kadar izin verir. F-07 (gelecek dönemle feed kilitleme) ayrıca `poc_future_period_bricks_feed` ile doğrulandı (220012 kesinleşince 202402 reddedilir; admin geri alamaz).
**Etki:** M yayıncı ele geçirilirse kesici etkisiz; R-01 hâlâ geçerli.
**Öneri:** `period ≤ yyyymm(now)` zincirde; `finalize` arası asgari süre (ör. ≥ 20 gün) ve/veya kümülatif değişim (24 saatte %X); admin `reset_period` (timelock'lu).

## R-04…R-13 notları
- **R-04:** PoC pay transferiyle cooldown'un atlandığını doğruladı. R-02 ile birlikte "oracle'dan hemen önce LP çıkışı" korunmasızdır. Öneri: cooldown'ı pay mint'ine bağla (transfer hook / LP pozisyonunu kilitle) ya da `lp_withdraw`'ı oracle `published_ts` sonrası N slotta engelle.
- **R-05:** pause tasfiyeyi de keser; yetkili admin aynı anda kötü borç yaratabilir. Öneri: pause'da `liquidate` + `close_position` + `withdraw` (pozisyonsuz) serbest, yalnızca artırma/`lp_deposit` dursun.
- **R-06:** parametre doğrulamasına `max_oi * 2 <= skew_scale` ekle (veya `fill_price` için alt sınır/clamp).
- **R-07:** `freeze_funding` yalnızca bir işlem çağırırsa çalışır. Öneri: `view.status` Active'e dönerken `last_funding_ts = published_ts` ile boşluğu kapat.
- **R-08:** `assertDevnet` yerine genesis-hash doğrulaması (`getGenesisHash` devnet) kullan.
- **R-09/R-10:** ikinci bağımsız kaynak (ör. TCMB/başka veri sağlayıcı) ve yayıncıda `|yeni−son|/son ≤ max_period_change_bps` ön kontrolü + anormallikte insan onayı.
- **R-11:** öneri: kendi kendini kapatma tasfiye eşiği altındaysa tasfiye ücretini (keeper payı hariç) yine uygula.
- **R-12:** `timelock_secs`'e mainnet'te ≥ 48 saat zorlayan program sabiti/feature.

## F-xx ile karşılaştırma (yazarın kayıtlarına karşı)
- F-01, F-03, F-08–F-14 ile **çelişki yok**; F-01 düzeltmesi (min ilk yatırım) yeniden okundu, yeterli.
- F-02 → **R-02 ile yükseltildi (Medium→High)**; F-04 → R-05 ile genişletildi; F-05 → R-04 ile kanıtlandı, "Accepted" gözden geçirilmeli; F-07 → R-03 ile birlikte Medium.
- Yazarın varsayımı 2 ("azaltma/kapatma her durumda") **R-01'in kaynağıdır**; varsayım 1 (vault == total_collateral + lp_assets) PoC'lerin tümünde korundu (R-01/R-02 muhasebe hatası değil, fiyat/ekonomi hatası).
- Doğrulananlar (olumsuz bulgu yok): imza/owner/`has_one`/PDA seed+bump kontrolleri, hesap kapatma (`close_position_account`) ve yeniden `init`, token programı ve mint/vault bağlama, vault bağışı etkisiz (iç sayaç), `checked_*` aritmetiği ve yuvarlama yönleri, funding işaret/yuvarlama, publisher sır yönetimi (`.env*`, `keys/` gitignore'da; hata mesajlarında URL/anahtar sızmıyor).

## Düzeltme güncellemesi (2026-12-08, ikinci tur sonrası)

| ID | Yeni durum | Değişiklik |
|---|---|---|
| R-01 | **Fixed** | `perp lib.rs trade()`: feed `Halted` iken azaltma/kapatma dahil işlem reddedilir (`OracleHalted`). Admin `resume_feed` sonrası işlem devam eder. Testler: `poc_halted_feed_still_prices_close` (regresyon), `neg_halted_oracle_blocks_increase_and_liquidation_allows_close` güncellendi. |
| R-03 / F-07 | **Fixed (kısmen)** | `oracle`: `open_round` ve `finalize` içinde `period <= şimdiki ay (UTC)` (`PeriodInFuture`). Gelecek dönemle feed kilitleme ve takvimden hızlı yürütme kapandı. **Kalan:** feed gerideyse (normal 2 ay gecikme) M yayıncı geçmiş aylar kadar adımı (her biri <%5) art arda kesinleştirebilir; kümülatif değişim sınırı hâlâ önerilir. |
| R-02 | **Open (High)** | Tek bir yamayla kapanmaz: değer `finalize` öncesi `Round`'da herkese açık ve FRED zaten herkese açık. Gerçek çözüm tasarım kararı gerektirir (commit-reveal, giriş/çıkış arası asgari bekleme, güncellemeye bağlı dinamik ücret, ya da oracle penceresinde OI kilidi). Karar bekliyor. |

Doğrulama: `cargo test --workspace --lib` (oracle 7, perp 23), LiteSVM `oracle` 26, `perp` 15, `poc_oracle` 2, `poc_perp` 5 — hepsi geçti; `anchor build` temiz. **Yapılmadı:** `clippy -D warnings`, Trident fuzz yeniden çalıştırma (fuzz `FeedState`/saat varsayımları değişmediyse temiz beklenir ama doğrulanmadı), devnet'e yeniden deploy (yapılmaz).
Açık High: **1 (R-02)**.

### R-02 düzeltme notu: commit-reveal yeterli değildir
Önceki "commit-reveal düşünülebilir" önerisi geri çekildi. Açma (reveal) aşamasında ilk gösterilen değer yine zincirde görünür ve `finalize` ayrı/izinsiz kaldığı sürece [aç, finalize, kapat] saldırısı ilk reveal ile son reveal arasında sürer; ayrıca kaynak (FRED) zaten herkese açıktır. **Önerilen çözüm: güncelleme kilidi.** `open_round` `FeedState.pending_since = now` yazar; perp, `pending_since + LOCK_SECS` (ör. 24 saat) dolmadan ve `finalize` olmadan pozisyon artırmayı, `lp_deposit` ve `lp_withdraw`'ı reddeder; `finalize` kilidi kaldırır. Kalan risk: yayıncı `open_round` çağırmadan önceki FRED→zincir gecikmesi (F-02, yapısal, yayıncının hızlı açmasıyla azalır). Kilit DoS'u süre sınırlı ve dönem başına bir kez açılabildiği için sınırlı.

### R-02 güncelleme: güncelleme kilidi uygulandı (2026-12-08)
**Durum: Fixed (zincir üstü sızıntı yolu); F-02'nin yapısal kısmı Accepted.**
- `FeedState.pending_since` eklendi (yeni alan → hesap düzeni değişti; **eski devnet feed'leri uyumsuz, yeniden `initialize_feed` + yeni market gerekir**). `open_round` kilidi başlatır (yoksa ya da süresi dolduysa), `finalize` kaldırır; `UPDATE_LOCK_SECS = 24 saat`, kilit süre dolunca kendiliğinden biter (DoS sınırlı).
- Perp: kilit sırasında işlemler reduce-only (`trade()`), `lp_deposit`/`lp_withdraw` (OI ≠ 0 iken) `UpdatePending` ile reddedilir.
- PoC `poc_atomic_oracle_update_frontrun` artık saldırının reddedildiğini, LP kilidini ve finalize sonrası kilidin kalktığını doğrular; `poc_update_lock_expires_without_finalize` ve oracle `open_round_sets_pending_and_finalize_clears_it` eklendi.
- **Kalan (kabul):** yayıncı `open_round` çağırmadan önce FRED'i okuyan biri eski fiyattan pozisyon açabilir (F-02). Yayıncılar yayın gününde hızlı `open_round` yapmalı. Kilit sırasında zaten açık pozisyonu kapatmak mümkündür.
- Doğrulama: oracle birim 7, perp birim 23, LiteSVM oracle 27, perp 15, poc_oracle 2, poc_perp 6 — hepsi geçti. `publisher/src/idl/roofline_oracle.json` yeni IDL ile güncellendi.
- **Yapılmadı:** Trident fuzz (`trident-tests/fuzz_0` `FeedState` literalleri ve üretilmiş `types.rs` yeni alanla uyumsuz, yeniden üretilmeli), clippy, devnet yeniden deploy.
**Açık High: 0.** (R-03'ün kümülatif değişim sınırı Medium olarak açık.)

### Doğrulama güncellemesi — fuzz ve clippy (2026-12-08)
- **Trident fuzz:** `trident-tests/fuzz_0/types.rs` ve `test_fuzz.rs` `FeedState.pending_since` alanına göre güncellendi (types.rs elle düzenlendi; Trident yeniden üretirse alan zaten gelir). Yeni `.so` ile ~10,5 dk koşu: panik/değişmez ihlali çıktısı yok, çıkış 0. Not: koşu sırasında iterasyon sayısı yazdırılmadı; oracle/kilit akışları fuzz'da doğrudan hesap yazımıyla modellendiğinden `UpdatePending` yolu fuzz'da denenmez (LiteSVM testleri kapsar).
- **Clippy:** `cargo clippy --workspace --all-targets -- -D warnings` temiz (kilit koduna eklenen `map_or` uyarısı düzeltildi). Sonrasında `anchor build` ve LiteSVM testleri (oracle 27, perp 15, poc_oracle 2, poc_perp 6) yeniden yeşil.
- Hâlâ yapılmadı: `cargo audit` yeniden çalıştırma, devnet yeniden deploy.


---

# Bağımsız üçüncü tur (temiz oturum) — 2026-12-08

> Bu bölüm, kodu yazmayan ayrı bir oturum tarafından yazıldı. Önce `CLAUDE.md` §4–§7 ve `REVIEW_BRIEF.md`, sonra tüm
> `programs/*` ve `publisher/src` okundu; `PROGRESS.md` açılmadı. Mevcut kayıtlar (F-xx, R-xx, "Fixed" iddiaları) kod
> okunduktan **sonra** karşılaştırıldı ve korunmuştur. Program kodunda **değişiklik yapılmadı**; yalnızca PoC eklendi
> (`tests/poc_review3.rs`, `tests/Cargo.toml`'a `[[test]]` satırı).
> Araçlar: elle satır satır inceleme + LiteSVM PoC (gerçek `.so` ikilileri); `cargo clippy --workspace --all-targets -- -D warnings` temiz;
> `cargo audit` yeniden çalıştırıldı (RUSTSEC-2026-0620 curve25519-dalek, bincode/libsecp256k1 unmaintained, rand unsound: F-13 ile aynı, değişiklik yok);
> mevcut `poc_perp` (6) ve `poc_oracle` (2) hâlâ geçiyor.
> **`/security-review` çalıştırılamadı:** skill `origin/HEAD...` diff'ine bağlı, depoda uzak (remote) yok ve bekleyen program-kodu değişikliği de yok (komut `unknown revision` ile düştü); yerine tam kaynak taraması yapıldı.
> Çalıştırma: `cd tests && CARGO_TARGET_DIR=$HOME/rl-target-tests cargo test --offline --test poc_review3 -- --nocapture --test-threads=1` (4 PoC; **geçmesi = açığın kanıtlanması**).
> **Bu bir iç denetimdir, bağımsız profesyonel denetimin yerini tutmaz.**

**Sonuç: bu turda 2 yeni High açıldı (N-01, N-02). R-02 "Fixed" durumu geçersiz: güncelleme kilidi tek bir yayıncıyla (hatta kazara) etkisiz kalıyor. CLAUDE.md §7.7 gereği düzeltilene kadar demo yapılmaz.**

| ID | Önem | Başlık | Dosya:satır | Durum | PoC | Düzeltme |
|---|---|---|---|---|---|---|
| N-01 | **High** | Güncelleme kilidi yalnızca `open_round`'da kurulur ve 24 saatte sona erer: tek yayıncı turu erken açarak kilidi etkisiz kılar; R-02 atomik front-run geri gelir | `oracle lib.rs:75-102`, `state.rs:6,103-105`, `perp lib.rs:351` | Open | `poc_n01_preopened_round_defeats_update_lock` | — |
| N-02 | **High** | Kilit "reduce-only" ama azaltma/kapatma/teminat çekme **eski fiyattan** serbest: bilgili pozisyon sahibi zararı LP'ye yıkarak çıkar | `perp lib.rs:343-364`, `engine.rs:144-165`, `lib.rs:138-152` | Open | `poc_n02_informed_exit_during_lock` | — |
| N-03 | Medium | Açılışta havuz kapasitesi kontrolü yok; kazanan tarafın kârı sessizce kırpılıp pozisyon yine de kapanır (kullanıcı fonu kaybı) | `engine.rs:51-56,144-245`, `lib.rs:174-177` | Open | `poc_n03_thin_pool_clips_winner_profit` | — |
| N-04 | Medium | Settle edilmemiş funding LP değerlemesinde yok + `settle_funding` izinsiz: yeni LP, birikmiş funding'i settle ettirip önceki LP'lerin gelirinden pay alır (F-06'nın sömürülebilir hâli) | `engine.rs:346-358`, `lib.rs:228-236,248-258` | Open (F-06 "Accepted" yeniden değerlendirilmeli) | `poc_n04_funding_dilution_sandwich` | — |
| N-05 | Low | Tek yayıncı, `open_round`'u (ücretsiz, tek imza) farklı dönemlerde tekrarlayarak ≤ (açık dönem sayısı) gün boyunca işlemleri reduce-only + LP'yi kilitli tutabilir | `oracle lib.rs:75-91` | Open | N-01 PoC'unun tersi (kod okuma) | — |
| N-06 | Low | Hatalı/uyuşmayan tur geri alınamaz: `submit` yayıncı başına tek, round `init`: eşik altı uyuşmada o dönem kalıcı ölür (yalnızca sonraki dönem kesinleşir) | `oracle lib.rs:105-120,148-154` | Open | kod okuma | — |
| N-07 | Low | `liquidate` kilidi (`update_pending`) kontrol etmiyor: kullanıcı yeni fiyatla sağlıklı olacak pozisyon eski fiyattan tasfiye edilebilir (keeper'ın bilgi üstünlüğü) | `perp lib.rs:187-197` | Open | kod okuma | — |
| N-08 | Low | Zararı teminatı aşan (insolvent) pozisyon sahibi kapatamaz (`InsufficientCollateral`: zarar tahsilinden sonra teminat < ücret); yalnızca Active iken keeper çıkarabilir, oracle Stale/Halted'de kilitli kalır | `engine.rs:223-225` | Open | kod okuma | — |
| N-09 | Info | `/security-review` bu depoda çalışmıyor (remote/diff yok); denetim akışı belgelenmeli | — | Info | — | — |

**Açık Critical: 0 · Açık High: 2 (N-01, N-02) · Açık Medium: 2 (N-03, N-04).**

## N-01 — Güncelleme kilidi tek yayıncıyla/kazara devre dışı (High)
**Kod:** `open_round` kilidi yalnızca `pending_since == 0 || now - pending_since >= UPDATE_LOCK_SECS (24h)` iken başlatır; `submit` ve `finalize`'a kadar hiçbir yerde yenilenmez. `Round` PDA'sı `init` olduğu için `open_round` bir dönem için **yalnızca bir kez** çağrılabilir. Perp `view.update_pending` yalnızca `now - pending_since < 24h` iken true.
**İstismar:** (1) Herhangi bir kayıtlı yayıncı (tek anahtar, M-of-N güven modeli dışında bir azınlık) sonraki dönemin turunu erken açar (`period ≤ takvim ayı` yeterli; veri gerçekte henüz yayınlanmamış olabilir). (2) 24 saat geçer, kilit biter; tur hâlâ kesinleşmemiştir. (3) Dürüst yayıncılar gerçek veri çıkınca `submit` eder (`open_round` artık çağrılamaz → kilit **yenilenmez**; publisher kodu da turu zaten var görüp atlıyor, `publisher/src/oracle.ts:46-52`). (4) M-ci gönderim indiği an saldırgan (aynı işlemde ya da yayıncı kendisi ise) `[artır, finalize, kapat]` atomik işlemi yapar; `finalize` izinsiz. Kazara varyant: ilk `open_round` ile M-ci `submit` arası >24 saat (yavaş yayıncı, RPC arızası) aynı sonucu verir.
**PoC:** %3'lük güncelleme, 2000 USDC teminat, 5 birim → tek işlemde **+48,94 USDC** risksiz kâr (yeni "lock" testinin tersi). `poc_n01_preopened_round_defeats_update_lock`.
**Etki:** R-02'nin kapattığı sızıntı yolu yeniden açılır; her dönem LP'den `|Δ| × boyut` çıkarılır (boyut `max_skew`/`max_oi`'ye ölçeklenir).
**Öneri (birini ya da birleşimini):** (a) Kilidi **veri görünür olduğunda** kur ve her `submit`'te yenile: `submit` `feed`'i `mut` alsın, `pending_since = now`; kilit yalnızca `finalize` ile (veya uzun bir üst zaman aşımı, ör. 7 gün, ve yalnızca yeni `submit` ile uzatılarak) kalksın. (b) `finalize` anında `feed.published_slot/ts` yaz; perp, `slot ≤ published_slot + K` iken artırmayı reddetsin (aynı işlemde finalize + trade engellenir). (c) `open_round`'u sınırla: dönem ayı bitmeden açılamasın veya turun `opened_ts`'i submit'lerin kilidini ayrıca belirlesin. (d) `finalize`'ı yalnızca yayıncılara aç ya da `finalize` ile aynı işlemde perp'e CPI/ixn engeli (instruction-sysvar) koy.

## N-02 — Kilit sırasında bilgili çıkış eski fiyattan serbest (High)
**Kod:** `trade()` kilitte `active=false` → reduce-only; ama azaltma/kapatma `view.value` (eski index) ile fiyatlanır. `withdraw_collateral` açık pozisyonla kilitte de çalışır (`active` kilidi içermez). Yeni değer `finalize`'dan önce `Round.values`'ta herkese açık. AUDIT R-02 notu bunu "kabul" diye bırakmıştı ("Kilit sırasında zaten açık pozisyonu kapatmak mümkündür"); ancak bu, saldırının **simetrik yarısıdır**: yeni fiyat aleyhine olan pozisyon sahibi zararı almadan çıkar, zarar LP'ye geçer.
**PoC:** 5 birim long açık; sonraki dönem −%3 olarak 2 yayıncıdan zincirde görünür; açma reddedilir ama `close_position` başarılı; teminat 1998.25 → 1996.30 USDC (yalnızca ücret/prim), kaçınılan zarar **≈52,5 USDC**; `lp_assets` bu kadarı zarar yazmadan kalır. `poc_n02_informed_exit_during_lock`.
**Etki:** LP'nin aylık sistematik zararı; kilit yalnızca yönü kendi lehine olanların yeni pozisyonunu engeller, aleyhine olanın çıkışını değil.
**Öneri:** Kilit boyunca fiyat bilgisi asimetrisi kapatılmalı: (a) kilitte azaltma/kapatma/teminat çekme da reddedilsin (yalnızca `deposit_collateral` serbest; kilit zaten sınırlı süreli), veya (b) kilitte tüm işlemler bekleyen değerle (medyan) fiyatlansın/`finalize`'dan sonra uygulansın, veya (c) güncelleme-bağımlı dinamik ücret. (a) en basit ve R-02/N-01 düzeltmesiyle uyumludur. Likidasyon için N-07'ye bak.

## N-03 — Havuz kapasitesi kontrolü yok, kâr sessizce kırpılır (Medium)
**Kod:** `apply_cash` pozitif nakitte `min(cash, lp_assets)` öder ve hata vermez; `apply_trade` açılışta yalnızca `max_oi`/`max_skew` sınırlar, havuzun karşılayabilirliğini (`lp_assets` ≥ x × OI/skew) kontrol etmez. LP rezervi yalnızca **çekimde** (`check_lp_reserve`) var; dengeli defterde (skew=0) rezerv 0'dır ve LP neredeyse tamamını çekebilir.
**PoC:** havuz ≈1 USDC; trader 1750 USDC notional açar; +%4 → beklenen kâr ≈70 USDC, `close_position` başarılı ama yalnızca **0,93 USDC** ödenir; pozisyon kapanır, fark kalıcı kaybolur (muhasebe değişmezi korunur: kayıp kullanıcıda). `poc_n03_thin_pool_clips_winner_profit`.
**Etki:** kullanıcı fonu kaybı (karşı taraf riski kullanıcıda), ince havuzda LP çıkışı sonrası "ilk kapatan kaybeder" yarışı; havuz pozisyon boyutuna göre güvence vermez.
**Öneri:** açılışta `lp_assets ≥ k × max(long_oi, short_oi) × index` (veya skew bazlı) şartı; kâr kırpılacaksa işlemi `PoolInsufficient` ile reddet ya da alacağı IOU olarak kaydet; `check_lp_reserve`'i brüt OI'ye (en az `max(long,short)` notional'ı × bps) bağla.

## N-04 — Settle edilmemiş funding ile LP seyreltme (Medium)
**Kod:** funding yalnızca pozisyon başına, işlem/settle anında `lp_assets`'e yansır; `pool_value_for_deposit/withdraw` birikmiş ama settle edilmemiş funding'i içermez (F-06). `settle_funding` izinsiz ve fiyatlama arası.
**İstismar:** uzun süre tek yönlü skew → LP'ye birikmiş alacak. Saldırgan **alacak yansımadan** `lp_deposit` yapar (pay eski fiyattan), sonra herkesin pozisyonunu `settle_funding` ile settle eder; cooldown sonrası çeker ve önceki LP'lerin gelirinden orantılı pay alır. PoC (aşırı büyük OI ile, oransal): 20 gün birikmiş funding, lp2 10M USDC yatırır, 1 gün sonra çeker → **+166.075 USDC** (%1,66) kazanç; tersi yönde (LP funding öder) mevcut LP'ler erken çıkarak zarardan kaçar. `poc_n04_funding_dilution_sandwich`.
**Etki:** LP'ler arası değer transferi; cooldown (≤30 gün param) yalnızca bekletir.
**Öneri:** toplu bekleyen funding'i değerlemeye kat: `Market`'te `Σ size_i × last_funding_index_i` (i128) tut (pozisyon değişimlerinde güncelle) → `pending = funding_index × net_size − Σ(size_i × last_idx_i)` fiyatlamada kullan; veya `lp_deposit/withdraw` öncesi `advance_market_funding` zorunlu kıl ve aynı işlemde settle edilmemiş kısmı dikkate al.

## N-05…N-09 notları
- **N-05:** bkz. N-01 öneri (c); `open_round` için dönem başına tek yayıncı/bekleme veya kilit yalnızca `submit` ile başlasın.
- **N-06:** `submit` düzeltmeyi desteklemiyor; öneri: yayıncı başına `update_submission` (finalize öncesi) veya admin/timelock'lu `reset_round`.
- **N-07:** `liquidate`'e `!view.update_pending` ekle (kilit sırasında tasfiye yok) ya da tasfiye fiyatını bekleyen değerle sınırla.
- **N-08:** kapatmada `fee > collateral` ise ücreti `min(fee, collateral)` yap (tasfiyedeki gibi), kapatma hata vermesin.
- **N-09:** denetim akışında `/security-review` yerine elle tarama + PoC kullanıldı; depoya remote eklenince komut çalıştırılmalı.

## Önceki kayıtlarla karşılaştırma (üçüncü tur)
- R-02 "Fixed" **doğru değil**: kilit yalnızca `open_round` zaman damgasına bağlı ve yenilenmiyor (N-01); çıkış tarafı da açık (N-02). R-02 yeniden **Open (High)** sayılmalı.
- F-06 → N-04 ile sömürülebilir kanıtlandı; F-10 → N-03 ile kullanıcı fonu kaybı etkisi gösterildi (Info → Medium önerilir).
- Çelişki yok: F-01 düzeltmesi (yeniden okundu), vault bağışı etkisiz, hesap doğrulama (signer/owner/has_one/seeds/mint/vault), `close_position_account`, token program kimliği, aritmetik/yuvarlama yönleri, funding işaret/ölçek (elle birim analizi: `advance_funding` 1e15/1e12 ölçekleri tutarlı), `liquidate` muhasebesi (`vault == total_collateral + lp_assets` her adımda), admin/`has_one`.
- Yazar varsayımı 1 (muhasebe değişmezi), 3, 4, 6: doğrulandı. Varsayım 2 ("azaltma/kapatma her durumda") N-02'nin kaynağı. Varsayım 7 doğru: fuzz bu bulguların hiçbirini kapsamaz (kilit/zaman/oracle akışı fuzz'da doğrudan hesap yazımıyla modelleniyor).
- Publisher: sır yönetimi ve girdi doğrulaması yeniden okundu, yeni bulgu yok (R-08/R-09/R-10 geçerli); N-01'in kazara varyantı için publisher'ın turu yalnızca bir kez açması (`oracle.ts:46-52`) ve kilidin yenilenmemesi birlikte etkili.

## Üçüncü tur düzeltme güncellemesi (2026-12-08)

| ID | Yeni durum | Değişiklik |
|---|---|---|
| N-01 | **Fixed (doğrulanmadı: yeniden bağımsız inceleme bekliyor)** | `oracle submit`: `feed` artık `mut`; her `submit` `pending_since = now` yazar → kilit son gönderimden itibaren 24 saat sürer ve `finalize` ile kalkar; erken açılmış tur kilidi artık etkisiz bırakamaz. IDL güncellendi (`publisher/src/idl/roofline_oracle.json`, `submit.feed` writable). |
| N-02 | **Fixed** | `perp trade()` ve `withdraw_collateral` (açık pozisyonla) kilit sırasında `UpdatePending` ile reddedilir (azaltma/kapatma dahil); `deposit_collateral` serbest. |
| N-07 | **Fixed** | `liquidate` kilit sırasında `UpdatePending`. |

Testler: `poc_n01`/`poc_n02` artık saldırının reddini doğrular (regresyon); `poc_atomic_oracle_update_frontrun` ve `poc_update_lock_expires_without_finalize` beklentisi `OracleNotActive` → `UpdatePending`. Sonuç: oracle birim 7, perp birim 23, LiteSVM oracle 27, perp 15, poc_oracle 2, poc_perp 6, poc_review3 4 geçti; `clippy --workspace --all-targets -D warnings` temiz; `anchor build` temiz.
**Kalan/yapılmadı:** N-03, N-04, N-05, N-06, N-08 açık; Trident fuzz yeniden koşulmadı; devnet'e yeniden deploy yapılmadı (`FeedState` düzeni değişmedi ama `submit` hesap meta'sı değişti → program yeniden dağıtımı gerekir, upgrade authority Squads'ta); kilit sırasında kullanıcılar çıkamaz (24 saate kadar) — bilinçli ödünleşim. N-01 için kalan risk: kötü niyetli yayıncı her `submit` ile kilidi uzatabilir (≤ 7 yayıncı × bir kez; N-05 ile sınırlı).
**Açık Critical: 0 · Açık High: 0 (N-01/N-02 düzeltildi, yeniden doğrulama gerekir) · Açık Medium: 2 (N-03, N-04).**

## Üçüncü tur düzeltme güncellemesi 2 — N-03, N-04 (2026-12-08)

| ID | Yeni durum | Değişiklik |
|---|---|---|
| N-03 | **Fixed (yeniden doğrulama bekliyor)** | `engine.rs`: pozisyon artıran işlem, `lp_assets ≥ POOL_COVER_BPS (%10) × büyük tarafın notional'ı` ister (`PoolInsufficient`); `apply_trade` havuzun karşılayamadığı kârı sessizce kırpmak yerine `PoolInsufficient` ile reddeder; `check_lp_reserve` aynı %10 brüt-OI örtüsünü LP çıkışında da zorlar. |
| N-04 | **Fixed (yeniden doğrulama bekliyor)** | `Market.size_idx_sum` (Σ size×last_funding_index) eklendi; `pending_funding()` ile settle edilmemiş funding: alacak yatırım fiyatına eklenir, borç çekim değerinden düşülür; `lp_deposit/lp_withdraw` OI varken önce funding'i ilerletir. Pozisyon boyutu/son indeks değişen her yol (`settle_position_funding`, `apply_trade`, `liquidate`) toplamı günceller. |

Testler: `poc_n03` artık ince havuzda açılışın reddini, havuz örtüsü sağlanınca kârın tam ödendiğini; `poc_n04` geç LP'nin önceki funding'den kazanç sağlayamadığını (−%0,09, protokol lehine yuvarlama/asimetri) doğrular; `poc_pool_empty_bricks_lp_deposits` artık ödenemeyen kârın `PoolInsufficient` ile reddini bekler. Geçti: oracle birim 7, perp birim 23, LiteSVM oracle 27, perp 15, poc_oracle 2, poc_perp 6, poc_review3 4; `clippy --workspace --all-targets -D warnings` temiz; `anchor build` temiz.
**Ödünleşimler / kalan:** (1) `Market` düzeni değişti (yeni alan) → mevcut devnet market'i uyumsuz, yeni market + yeniden deploy gerekir; perp IDL değişti, `app/` IDL'i yeniden üretmeli. (2) Aşırı hareketle (ör. oracle %5 üstü, admin resume sonrası) kâr havuzu aşarsa kazanan kapatamaz, havuz dolana kadar bekler (kırpma yerine bekleme). (3) Trident fuzz (`trident-tests` `Market` literal/`types.rs` yeni `size_idx_sum` alanı ve yeni hata kodu için güncellenmeli) yeniden koşulmadı. (4) N-05, N-06, N-08 açık.
**Açık Critical: 0 · Açık High: 0 · Açık Medium: 0 (N-03/N-04 düzeltildi; bağımsız yeniden doğrulama gerekir) · Açık Low: N-05, N-06, N-08.**

### Fuzz ve uygulama güncellemesi (2026-12-08)
`trident-tests/fuzz_0/types.rs` `Market.size_idx_sum` ile güncellendi (derleniyor); `app/src/idl/*.json` yeni IDL'lerle yenilendi. Trident fuzz ~11 dk (660 sn `timeout` ile kesildi, çıkış 124 = süre sonu) panik/değişmez ihlali çıktısı **vermeden** koştu; harness oracle/kilit akışını doğrudan hesap yazımıyla modellediği için N-01/N-02 kapsam dışıdır. `app/src/lib/math.ts` ön izleme matematiği yeni havuz örtüsü/funding değerlemesini henüz modellemiyor.

### N-08 düzeltmesi (2026-12-08)
| ID | Yeni durum | Değişiklik |
|---|---|---|
| N-08 | **Fixed** | `engine.rs apply_trade`: azaltma/kapatmada ücret `min(ücret, kalan teminat)` ile sınırlanır; zararı teminatı aşan sahip artık pozisyonu kapatabilir. Artıran işlemler tam ücreti ister. |

Doğrulama: perp birim 23, LiteSVM oracle 27, perp 15, poc_oracle 2, poc_perp 6, poc_review3 4 geçti; `clippy -D warnings` temiz. **Açık Low: N-05, N-06.** Açık Critical/High/Medium yok (N-01…N-04 bağımsız yeniden doğrulama bekliyor).

### Devnet yeniden deploy + doğrulama (2026-12-08)
- Her iki program SBPF v3 olarak yeniden derlenip **Squads 2-of-3 vault'u üzerinden yükseltildi** (tx #4 oracle, #5 perp; `scripts/upgrade-via-squads.ts`; programlar önce `program extend` ile büyütüldü). Upgrade authority hâlâ vault. Yeni feed `NYXRSA3` ve yeni market (admin = vault, tx #6/#7) kuruldu; 3 yayıncı 202609 = 351.779522'yi 2-of-3 ile kesinleştirdi; 10.000 USDC tohum LP yatırıldı. Eski `NYXRSA2` market'i (eski düzen) kullanımdan kalktı.
- `scripts/e2e-devnet.ts` yeni market üzerinde **geçti** (short/long aç-kapat, teminat çek, hesap kapat, LP yatır, cooldown reddi, LP çek).
- **Trident fuzz** N-08 sonrası yeniden koşuldu (327.051 STATS satırı, panik/değişmez ihlali yok, çıkış 0). Kilit/oracle akışı yine doğrudan hesap yazımıyla modellendiği için N-01/N-02 fuzz kapsamında değil.
- Arayüz ön izleme matematiği (`app/src/lib/math.ts`) havuz örtüsünü, kâr ödenebilirliğini, kapatmada ücret sınırını, settle edilmemiş funding'i ve güncelleme kilidini modelliyor; `tsc` ve `next build` temiz.

### N-05 ve N-06 düzeltmesi (2026-12-08)
| ID | Yeni durum | Değişiklik |
|---|---|---|
| N-05 | **Fixed** | `oracle open_round`: son kesinleşen dönemden sonraki **ilk ay** dışında tur açılamaz (`PeriodNotNext`; `logic::next_period`). Tek yayıncı farklı dönemlerde tur açıp kilidi zincirleyemez. Ay atlamak gerekirse aylar sırayla kesinleştirilmelidir (publisher bunu açık hata mesajıyla bildirir). |
| N-06 | **Fixed** | Yeni talimat `update_submission(period, value)`: yayıncı kendi önceki gönderimini tur kesinleşmeden düzeltebilir (`NoSubmission`, `RoundFinalized`, `NotPublisher`). **Kilidi yeniden kurmaz** (aksi halde tek yayıncı kilidi sonsuza kadar tutabilirdi); düzeltilen değer kilit dolmuş bir turda görünür kalabilir — kabul edilen küçük risk. Publisher değer değiştiyse otomatik düzeltir. |

Testler: `logic` birim 8 (+1), LiteSVM oracle 32 (+5: düzeltme sonrası kesinleşme, kilit yenilenmemesi, kesinleşmiş/gönderimsiz/yabancı reddi, ay atlama reddi); perp 15, poc_oracle 2, poc_perp 6, poc_review3 4, publisher 8 geçti; `clippy -D warnings` temiz. Oracle devnette Squads tx #8 ile yükseltildi (FeedState düzeni aynı, `NYXRSA3` etkilenmedi; publisher duman testi geçti). IDL'ler yenilendi.
**Açık Critical/High/Medium/Low yok** (N-01…N-04 bağımsız yeniden doğrulama bekliyor).


---

# Bağımsız dördüncü tur (temiz oturum) — 2026-12-08

> Üçüncü turun düzeltmelerini (N-01…N-08) yeniden doğrulamak için, kodu yazmayan ayrı bir oturum tarafından yazıldı.
> **`PROGRESS.md` açılmadı.** Sıra: `CLAUDE.md` §4–§7 → `audit/REVIEW_BRIEF.md` → `programs/roofline_oracle/src/*`, `programs/roofline_perp/src/*`,
> `publisher/src/oracle.ts` → en son `AUDIT.md` (üçüncü tur + düzeltme güncellemeleri). **Program kodunda değişiklik yapılmadı**, devnete/ağa
> hiçbir şey gönderilmedi, commit atılmadı; yalnızca PoC eklendi: `tests/poc_review4.rs` (+ `tests/Cargo.toml` `[[test]]` satırı).
> **Bu bir iç denetimdir, bağımsız profesyonel denetimin yerini tutmaz.** (`/security-review` bu turda çalıştırılmadı: dal/diff tabanlı, uzak depo yok; yerine elle satır satır inceleme + LiteSVM/native PoC.)

## Sonuç (özet)

| Düzeltme | Hüküm | Gerekçe (kısa) |
|---|---|---|
| N-01 | **Kısmen doğrulandı** | Orijinal yol (erken `open_round` + 24 sa bekleme) kapandı: her `submit` kilidi yeniden kurar (`oracle lib.rs:119`); `poc_n01` regresyonu geçer. Ancak kilit son `submit`'ten 24 sa sonra, `finalize` olmasa da biter → "M-ci yayıncı bekler" / "finalize geciktirilir" varyantı **hâlâ atomik front-run yapar** (V-01, `poc_v01_…`: +48,94 USDC). |
| N-02 | **Doğrulandı** | `trade()` (azaltma/kapatma dahil), `withdraw_collateral` (açık pozisyonla), `liquidate`, `lp_deposit`/`lp_withdraw` (OI≠0) `UpdatePending` ile reddedilir; `deposit_collateral` ve pozisyonsuz çekim serbest. Bedeli: kilit süresince (≤ ~48 sa/ay, V-05) çıkış yok. |
| N-03 | **Doğrulandı (yan etki var)** | Açılışta %10 havuz örtüsü + `pnl <= lp_assets` zorunlu; sessiz kırpma yok (`poc_n03` regresyonu, `v05`). Yan etki: hedge'li defterde LP net-PnL=0 ile örtüye kadar çekebilir; sonra kazanan kapatamaz (V-03, `poc_v03_…`). Kullanıcı fonu **kaybolmaz**, kilitlenir. |
| N-04 | **Doğrulandı** | `size_idx_sum` her yolda (`apply_trade`, `settle_position_funding`, `liquidate`; kapatma = `apply_trade(-size)`) **tam** eşit: 60 tur × 300 adım rastgele işlem/settle/tasfiye sonrası `size_idx_sum == Σ size·last_idx` ve `pending_funding ≤ Σ owed ≤ pending_funding + n` (`v04_…`). Yuvarlama protokol lehine, i128 taşma ufku pratikte yok (V-08). |
| N-05 | **Kısmen doğrulandı** | `feed.period ≠ 0` iken yalnızca sonraki ay açılır (`PeriodNotNext`). Ama `feed.period == 0` (önyükleme) iken her `period ≤ şimdi` açılabilir; kalan turlar sonradan `submit` ile kilidi yeniden kurar ve `finalize` "sonraki ay" kuralını **denetlemediği** için ay atlayarak kesinleşebilir (V-02, `poc_v02_…`). Mevcut devnet feed'i (`NYXRSA3`, dönem 202609) önyüklemeyi geçti → fiilî etki yok. |
| N-06 | **Doğrulandı** | `update_submission`: kayıtlı yayıncı + mevcut gönderim + `!finalized` + `period` eşleşmesi; kilidi yenilemez (kod + `oracle` testleri). Tur çoğunluğu oluştuktan ve kilit dolduktan sonra değer değişimi mümkün, ama `max_round_deviation_bps` (%0,5) ile sınırlı ve V-01 ile aynı sınıf (ayrı bulgu değil). Tek-yayıncı kilidi sonsuz tutamaz (açma 1 + gönderim 1/dönem). |
| N-07 | **Doğrulandı** | `liquidate` `!view.update_pending` ister (`perp lib.rs:195`). |
| N-08 | **Doğrulandı** | Ücret yalnızca **artıran/flip** olmayan işlemde `min(ücret, kalan teminat)`; artıranlar tam ücreti ister (`v06_…`). Ücretsiz işlem yolu bulunamadı: kâr realize edilmeden `apply_cash` teminatı kâr kadar artırır, ücret ≈ %0,1 ≪ kâr. Kötü borç artmaz (ücret kesilmesi ≤ ücret). |

## Yeni bulgular

| ID | Önem | Başlık | Dosya:satır | Durum | PoC | Düzeltme |
|---|---|---|---|---|---|---|
| V-01 | **Medium** | Güncelleme kilidi son `submit`'ten 24 sa sonra, `finalize` olmadan da biter: M-ci (pivot) yayıncı bekleyip `[artır, submit, finalize, kapat]` atomik yapar; ya da çoğunluk oluşmuş tur 24 sa `finalize` edilmezse herkes yapar | `oracle state.rs:6,103-105`, `oracle lib.rs:96-98,119` | Open | `poc_v01_pivotal_publisher_waits_out_lock` (+48,94 USDC, 2000 USDC teminat, 5 birim, +%3) | — |
| V-02 | Low | Önyükleme (`feed.period==0`) penceresi `open_round`'daki "sonraki ay" kuralını atlar; artık turlar sonradan `submit` ile kilit yeniler; `finalize` `next_period` denetlemez → ay atlayarak kesinleştirme | `oracle lib.rs:87-92,154` | Open | `poc_v02_bootstrap_leftover_rounds` | — |
| V-03 | Low | Havuz-kapasite kilitlenmesi: hedge'li defterde (net PnL≈0) LP %10 örtüye kadar çıkar; fiyat sıçramasından sonra kazanan `close_position` → `PoolInsufficient`; kaybeden sağlıklıysa tasfiye edilemez, kapatmaya zorlanamaz | `engine.rs:236,426-436` | Open (tasarım ödünleşimi) | `poc_v03_winner_blocked_after_lp_drain` (LP 2000'den 210 USDC bırakır; kazanan ~350 alacak, kapatamaz) | — |
| V-04 | Low | Feed canlılığı: yalnızca tam olarak `P+1` kesinleştirilebilir ve admin için atlama/sıfırlama yok; M yayıncı `P+1`'de uyuşamazsa (veri yok/ayrışma) feed takılır → 75 gün sonra `Stale`: OI≠0 iken LP çekimi ve tasfiye durur (yalnızca azaltma/kapatma açık) | `oracle lib.rs:81-92,147-202`, `perp lib.rs:311-313` | Open (kısmi kurtarma var) | kod okuma | — |
| V-05 | Info | Tek yayıncı anahtarı ayda ≤ ~48 sa (open + 24 sa'ye yakın bir `submit`) tüm çıkış/tasfiye/LP işlemlerini dondurabilir; her dönem bir kez (N-05 sınırı), sonraki aya kadar tekrarlanamaz | `oracle lib.rs:96-98,119` | Accepted (sınırlı DoS) | kod okuma | — |
| V-06 | Info | N-08: insolvent sahip tasfiye ücreti/keeper ödülü olmadan kendi kapatır (R-11'in uzantısı); `fee.min(collateral)` ücretsiz-işlem yolu açmaz | `engine.rs:238-244` | Accepted | `v06_fee_cap_only_bites_when_collateral_exhausted` | — |
| V-07 | Info | R-06 hâlâ geçerli: `validate_params` `max_oi`'yi `skew_scale`'e bağlamıyor; yanlış parametrede azaltma/tasfiye ile |skew| ≥ `skew_scale/2` olursa `fill_price` `MathOverflow` döner (işlem kilidi). Devnet parametreleri güvenli (`skew_scale=2e10`, `max_oi=2e9`) | `engine.rs:25-48`, `math.rs:50-64` | Open (yalnızca yanlış yapılandırmada) | kod okuma | `max_oi * 2 <= skew_scale` ekle |
| V-08 | Info | (a) `size_idx_sum`/`funding_index` i128 taşma ufku varsayılan parametrelerde >1000 yıl, uç parametrelerde (~%100/gün tavan) ~170 yıl; (b) yatırım fiyatı, tahsil edilemeyen (teminatı aşan) funding alacağını ve gerçekleşmemiş trader zararını da sayar → yeni LP hafifçe fazla öder (mevcut LP lehine, korumacı yön) | `engine.rs:377-384`, `math.rs:93-133` | Accepted | `v04_…` (muhasebe) | — |

**Açık Critical: 0 · Açık High: 0 · Açık Medium: 1 (V-01) · Açık Low: 3 (V-02, V-03, V-04).**
V-01 notu: üçüncü turda N-01 "High" idi çünkü **tek** yayıncı tek başına etkisiz kılabiliyordu. Düzeltmeden sonra saldırı, (i) bir yayıncının M-ci gönderimi bilerek 24 sa geciktirmesini **ve** dürüst yayıncıların `finalize`'ı o sürede çağırmamasını (ör. yalnızca M−1 dürüst yayıncı çevrimiçi) veya (ii) çoğunluk oluşmuş turun 24 sa `finalize` edilmemesini gerektirir; dürüst M yayıncı çevrimiçiyken yayıncı servisi hemen `finalize` eder. Bu yüzden Medium sayıldı; yine de CLAUDE.md §7.7 "Critical/High açıkken demo yok" kuralı bu durumda **engellemez**, ama mainnet öncesi kapatılmalı.

## Ayrıntılar

### V-01 — Kilit süre dolumuyla biter, `finalize` ile değil (Medium)
`view.update_pending = pending_since != 0 && now - pending_since < 24 sa`. `submit` kilidi yeniler (N-01 düzeltmesi), ama **son** gönderimden 24 sa sonra tur hâlâ kesinleşmemişse kilit kendiliğinden söner; bu sırada değer(ler) zincirde `Round.values` içinde görünür.
**İstismar (PoC):** 3 yayıncı, eşik 2. Yayıncı-0 turu açar ve gerçek değeri (+%3) gönderir (kilit kurulur; artırma `UpdatePending`). 24 sa + 1 dk sonra pivot yayıncı-1 tek işlemde `[trade(+5), submit(+%3), finalize, trade(−5)]` gönderir: `trade` kilit sönmüş olduğundan eski fiyattan kabul edilir, `submit` kilidi yeniler, `finalize` kaldırır, kapatma yeni fiyattan yapılır → **+48.940.131 atom (+48,94 USDC)** risksiz. Aynı yol, yayıncı olmayan biri için "çoğunluk oluşmuş ama 24 sa finalize edilmemiş tur" durumunda `[trade, finalize, trade]` olarak açıktır.
**Öneri:** kilit **yalnızca `finalize` ile** kalksın (üst zaman aşımı yalnızca "tur ölü" durumları için çok daha uzun, ör. 7 gün, ve bu süre dolunca da yalnızca `open_round` sonrası yeni `submit` ile uzasın); ya da `finalize` ile aynı slotta (`published_slot`) perp işlemlerini reddet (`slot > published_slot`), böylece `[trade, submit+finalize, trade]` atomikliği kırılır.

### V-02 — Önyükleme penceresi ve `finalize`'ın ay kuralı olmaması (Low)
`open_round` `feed.period != 0` iken yalnızca `next_period(feed.period)`'a izin verir. `feed.period == 0` iken herhangi bir `period ≤ şimdiki ay` açılabilir. PoC: yayıncı-0 `202609, 202612, 202701` turlarını açar; `202609` kesinleşir; ardından `202612`'ye `submit` kilidi (`pending_since = now`) yeniden kurar ve `finalize(202612)` **202610/202611'i atlayarak** başarılı olur (`finalize` yalnızca `period > feed.period` ister). Etki: kilit-DoS ve ay atlama yalnızca ilk kesinleşmeden önce açılmış turlarla sınırlı; devnette `NYXRSA3` zaten 202609'da. **Öneri:** `finalize`'a `feed.period == 0 || period == next_period(feed.period)` ekle; önyüklemede ilk dönemi `initialize_feed` parametresi yap.

### V-03 — Hedge'li defterde LP çıkışı ve kazananın kapatamaması (Low)
`check_lp_reserve` gerçekleşmemiş **net** trader kârını (`max(0, Σ)`) ve brüt OI'nin %10'unu şart koşar. W (long 5) ve S (short 5) dengeliyken net PnL = 0 ⇒ LP `lp_assets`'ı %10 örtüye (210 USDC) kadar çekebilir (PoC: 2000 → 210). Oracle +%20 yeniden fiyatlanınca W'nin kâr alacağı ≈ 350 > 210; `close_position` `PoolInsufficient` (6025) verir. S (teminat 5000, sağlıklı) tasfiye edilemez ve kapatmaya zorlanamaz; kaybedenin teminatı `total_collateral`'da olduğu için havuz tarafından kullanılamaz. Kısmi kapatma `pnl ≤ lp_assets` kadar mümkün; kalan alacak S kapatana/tasfiye olana dek bekler. Normal koşulda (aylık <%5, devre kesici) kâr < %10 örtü, bu yüzden yalnızca kesici aşıldıktan sonra `resume_feed` senaryosunda görülür. **Öneri:** örtüyü brüt kazanan kâr üst sınırına (ör. maks. izinli dönem değişimi × büyük taraf) bağla veya `lp_withdraw`'da brüt (netlenmemiş) trader kârını dikkate al.

### V-04 — Feed canlılığı / kurtarma (Low)
`open_round`/`finalize` yalnızca `P+1`'e izin verir. Yayıncılar `P+1` için `max_round_deviation_bps` içinde uyuşamazsa kurtarma: `update_submission` (yayıncı kendi değerini düzeltir) veya 48 sa timelock'lu `propose/execute_config_change` (yayıncı değişimi; kaldırılan yayıncının gönderimi `finalize`'da sayılmaz) — bunlar çalışır. Kurtarılamayan durum: kaynağın `P+1` değerini hiç yayımlamaması/yayıncıların hiç uzlaşmaması; admin dönemi atlatamaz. 75 gün sonra feed `Stale`: reduce-only, `liquidate` ve OI≠0 iken LP çekimi/yatırımı kapalı (LP fonları, trader'lar kapatana dek bekler). **Öneri:** timelock'lu admin `skip_period` (veya feed'i yeniden `initialize` etmeden değeri/dönemi ileri alan komut) ve Stale iken LP çıkışı için güvenli bir yol.

### V-05…V-08
Tabloya bakınız. V-05: kilit tetikleyicisi tek yayıncı anahtarıdır (ayda bir; dönem başına `open_round` + bir `submit`); fiyat aylık değiştiği için tasfiyenin ≤ 2 gün gecikmesi kötü borcu pratikte artırmaz. V-06/V-07/V-08: yeni risk yaratmayan notlar.

## Kontrol listesi (§7.6) — bu turda yeniden bakılanlar
- **Hesap/imza/PDA/tip karışıklığı:** `OpenRound/Submit/Finalize` `seeds + bump + has_one = config`, `AdminConfig/ResumeFeed` `has_one = admin`; perp `Trade/CollateralIo/Liquidate/SettleFunding/LpIo` `seeds + stored bump`, `has_one = market/owner/oracle_config/oracle_feed`, `oracle_feed.config == oracle_config`, `token::mint/authority`, `address = market.vault`, `Program<Token>`; `init_if_needed` yok; `UncheckedAccount` yok. `update_submission` ayrı `feed` hesabı alır ama yazmaz (yalnız `mut` meta). Yeni bulgu yok.
- **Aritmetik:** `checked_*`/i128 her yolda; `size_idx_sum` toplamı i128 `checked_add/sub`; `as` dönüşümleri sınırlı (`size as i128`, `i64` → `i128` genişleme); `to_u64` ile daraltma kontrollü.
- **Yeniden giriş:** CPI yalnızca SPL Token; durum token CPI'larından **önce** güncelleniyor (checks-effects-interactions), arbitrary CPI yok.
- **Hesap kapatma/yeniden canlandırma:** `close = owner` yalnızca boş pozisyon; kapatılan PDA `init_position` ile yeniden açılırsa `last_funding_index = funding_index`, `size = 0` ⇒ `size_idx_sum`'a katkı sıfır (tutarlı).
- **Oracle manipülasyonu:** medyan + sapma + devre kesici + `Halted` sticky; `update_submission` etkisi %0,5 bandıyla sınırlı.
- **Yayıncı (`oracle.ts`):** turu yalnızca yoksa açar, `update_submission`'ı değer değişirse çağırır, ay atlamayı açık hatayla reddeder; yeni bulgu yok.

## Çalıştırılan komutlar ve sonuçlar
(WSL Ubuntu, login shell; `MSYS_NO_PATHCONV=1 wsl -d Ubuntu -- bash -lc '…'`)
| Komut | Sonuç |
|---|---|
| `anchor build -p roofline_oracle` / `anchor build -p roofline_perp` | temiz; `target/deploy/*.so` zamanı kaynaktan sonra (oracle 12:34 > kaynak 12:32; perp yeniden derlendi 12:42) |
| `CARGO_TARGET_DIR=$HOME/rl-target-main cargo test --workspace --lib` | oracle **8**, perp **23** geçti |
| `cd tests && CARGO_TARGET_DIR=$HOME/rl-target-tests cargo test --offline --test perp --test oracle --test poc_perp --test poc_oracle --test poc_review3 --test poc_review4 -- --test-threads=1` | oracle **32**, perp **15**, poc_oracle **2**, poc_perp **6**, poc_review3 **4**, poc_review4 **6** — hepsi geçti (poc_review4'te V-01/V-02/V-03 geçmesi = açığın kanıtı; V-04/V-05/V-06 = muhasebe/sınır doğrulaması) |
| `cargo clippy --workspace --all-targets -- -D warnings` | temiz |
| **Çalıştırılmadı** | `cargo audit` (değişiklik yok), Trident fuzz (kilit/oracle akışı zaten harness dışında), devnet işlemleri (yasak), `/security-review` |

### V-01 ve V-02 düzeltmesi (2026-12-08)
| ID | Yeni durum | Değişiklik |
|---|---|---|
| V-01 | **Fixed (yeniden doğrulama bekliyor)** | `UPDATE_LOCK_SECS` 24 sa → **7 gün**; `Round.times` (gönderim zamanı) eklendi; `finalize` yalnızca son 7 günde yapılmış (taze) gönderimleri sayar. `update_submission` zamanı tazeler ama kilidi kurmaz. Sonuç: kilit söndükten sonra pivot yayıncı tek işlemde `[artır, submit, finalize, kapat]` yapamaz (diğer M−1 gönderim bayat → `NotEnoughSubmissions`); finalize edilebilmesi için M−1 taze gönderim gerekir ve bunlar kilidi zaten açık tutar. `poc_v01` artık reddi doğrular. |
| V-02 | **Fixed** | `finalize` da (ilk dönem hariç) `next_period` kuralını zorlar (`PeriodNotNext`); önyükleme artık turları ay atlatamaz. `poc_v02` reddi doğrular. |

**Kalan risk (kabul):** (1) Bir tur 7 gün boyunca kesinleşmezse bayat değerler zincirde görünür kalır ve kilit söner; dürüst yayıncılar yeniden göndermeden önce biri eski fiyattan açıp sonra finalize'ı bekleyebilir (yayıncı servisi 5 günden eski gönderimi otomatik tazeler). (2) Tek yayıncı anahtarı, veri henüz yokken tur açıp gönderim yaparak çıkış/LP/tasfiyeyi dönem başına ≤ 7 gün dondurabilir (V-05 genişledi: 24 sa → 7 gün; admin 2-of-3 + 48 sa timelock'la yayıncıyı değiştirebilir). Bilinçli ödünleşim. (3) `Round` düzeni değişti (yeni alan); yalnızca yeni turları etkiler, kesinleşmiş 202609 turu dokunulmaz.
Doğrulama: oracle birim 8, perp birim 23; LiteSVM oracle 35 (+3), perp 15, poc_oracle 2, poc_perp 6, poc_review3 4, poc_review4 6; publisher 8; `clippy -D warnings` temiz. Devnet: oracle Squads tx #9, perp tx #11 ile yükseltildi (perp, kilit sabitini oracle crate'inden aldığı için de yeniden dağıtıldı); duman + `e2e-devnet` geçti. **Açık Critical/High yok; Açık Medium yok** (V-01 bağımsız yeniden doğrulama bekliyor); Low: V-03, V-04.

### V-03, V-04, V-07 düzeltmesi (2026-12-08)
| ID | Yeni durum | Değişiklik |
|---|---|---|
| V-03 | **Mitigated** | `POOL_COVER_BPS` %10 → **%20** (açılışta ve LP çıkışında). Hedge'li defterde LP örtüye kadar boşaltsa bile +%20'lik yeniden fiyatlamada kazanan tam kapatır (`poc_v03` artık bunu doğrular). **Kalan:** devre kesici sonrası admin `resume_feed` ile %20'yi aşan bir sıçrama geçirirse kazanan, kaybeden kapatana/tasfiye olana dek tam kapatamaz (kısmi kapatma mümkün; fon kaybolmaz). |
| V-04 | **Fixed** | Yeni `oracle skip_period(skip_to)`: yalnızca admin (multisig) ve yalnızca feed `max_staleness_secs` kadar bayatsa (`FeedNotStale`); hedef ≥ sonraki ay ve gelecekte olmamalı (`InvalidSkip`, `PeriodInFuture`); `feed.period = skip_to`, kilit sıfırlanır, değer korunur (yeni finalize'a dek Stale okunur, büyük sıçrama kesiciyi tetikler). Test: `v04_admin_can_skip_a_stuck_stale_feed`. |
| V-07 | **Fixed** | `validate_params`: `max_oi * 2 <= skew_scale` (|skew| ≤ max_oi olabildiği için `fill_price` her zaman tanımlı). Birim testi eklendi. |

Doğrulama: oracle birim 8, perp birim 23; LiteSVM oracle 36 (+1), perp 15, poc_oracle 2, poc_perp 6, poc_review3 4, poc_review4 6 (V-03 regresyona çevrildi; `poc_n03` havuzu %20'ye göre büyütüldü); `clippy -D warnings` temiz; **Trident fuzz** ~11 dk, 332.561 STATS satırı, panik/değişmez ihlali yok, çıkış 0; `app` `tsc` temiz, IDL'ler ve `math.ts` (%20 örtü) güncellendi.
**Devnet: BU DEĞİŞİKLİKLER HENÜZ DEPLOY EDİLMEDİ.** Devnette çalışan sürüm V-01/V-02 düzeltmesidir (oracle tx #9, perp tx #11). Oracle yükseltmesi (yeni `skip_period`; program 10 KB daha büyüdü, `program extend` yapıldı) devnet RPC'sinin `write-buffer` sırasında verdiği "Max retries exceeded" hatası yüzünden tamamlanamadı; açık tampon/kayıp SOL yok. Yeniden denenecek: `scripts/build-v3.sh` → `write-buffer` → `set-buffer-authority` → `scripts/upgrade-via-squads.ts`. Perp de yeniden dağıtılmalı (örtü sabiti ve `validate_params`).
**Açık Critical/High/Medium yok.** Low: V-03 kalan kısım (yukarıda). V-01/N-xx için bağımsız yeniden doğrulama bekliyor.


## Beşinci tur: kapanış düzeltmeleri ve belgelenen sapmalar (2026-12-08; devnete deploy edildi, e2e geçti)
Bu tur kodu yazan oturum tarafından yapıldı; bağımsız inceleme değildir.

**Kodda düzeltilenler:** F-05/R-04 (LP cooldown pay transferiyle atlanamaz); `p.collateral -= amount` yerine `checked_sub`; oracle `close_round`; oracle `propose_param_change` (timelock'lu `max_*` değişimi); `production` özelliğiyle 48 saatlik timelock alt sınırı. `app/src/lib/math.ts` için Rust ile ortak golden-vector testi eklendi (`tests/golden/math_vectors.json`, 220 vektör).

**Bilinçli spec sapmaları (kabul, gerekçeli):**
1. *Halted oracle'da azaltma/kapatma da yasak* (CLAUDE.md yalnızca büyütmeyi yasaklar). Gerekçe: R-01 — halted fiyattan kapatma, devre kesicinin tetiklendiği şüpheli fiyattan kâr almaya izin verir. Stale'de azaltma/kapatma serbesttir.
2. *`update_pending` kilidi (en fazla 7 gün) işlem/teminat çekme/tasfiyeyi durdurur.* Gerekçe: N-02/N-07 — yeni değer yayınlanmak üzereyken eski fiyattan çıkış (sandviç) engellenir. Kilidin süresi sabit, yayıncı yeniden açarak uzatamaz (N-05). Bedel: kilit sırasında tasfiye de durur; kötü borç riski kabul edildi.
3. *`paused` iken çekim, kapatma, LP çekimi ve tasfiye durur.* Gerekçe: pause acil durum aracıdır; admin Squads vault'udur. Bedel: admin kötü niyetliyse fonlar donar (RV-P5). Mainnet için pause'a çıkış yolu/timelock gerekir.
4. *`collateral_mint` program içinde sabit adrese bağlanmadı.* `initialize_market` oracle admin'inin imzasını ister; mint seçimi yönetişim kararıdır (6 ondalık, freeze authority yok doğrulanır). Sabit adres, her dağıtım için yeniden derleme gerektirirdi.
5. *`resume_feed`/`skip_period` timelock'suz.* Yetki yalnızca admin Squads vault'undadır; mainnet'te Squads timelock'u sıfırdan büyük olmalı.
6. *Perp'te ayrı "LpVault" PDA'sı yok;* LP muhasebesi `Market` içinde, LP payı mint'i PDA. Tasarım sadeliği için kabul.

**Açık kalanlar:** V-01 ve N-01..N-04 için gerçek bağımsız temiz oturum doğrulaması; ayrı sahipli multisig üyeleri; oracle admin'i mevcut feed'de değiştirilemez (F-08; yeni feed'i admin = vault ile kurmak yeterli); bağımsız denetim firması. Ham araç çıktıları: `audit/logs/`.
