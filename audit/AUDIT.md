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
| F-05 | Low | LP payı transfer edilebilir: cooldown ikinci cüzdana pay göndererek atlatılabilir | `lib.rs:289-300` | Accepted | Cooldown asıl olarak aynı cüzdan sandviçini önler; fiyatlama zaten adil (bkz. F-09) |
| F-06 | Low | Tahakkuk etmiş ama settle edilmemiş funding LP değerlemesinde yok | `engine.rs:354-358` | Accepted | `settle_funding` herkese açık; keeper çağırır |
| F-07 | Low | Oracle `period` üst sınırı yok (yalnızca ≤ 2200): M yayıncının hatalı/gelecek dönemi kesinleştirmesi feed'i kilitler (monoton `period`) | `oracle lib.rs:80,97,119`, `logic.rs:40` | Accepted / önerilen iyileştirme | Zincirde `period ≤ yyyymm(now)` kontrolü eklenebilir; admin `reset` yok |
| F-08 | Low | `Market.admin` oluşturma anında oracle admin'inden kopyalanır; oracle admin'i değişirse pause yetkisi eski anahtarda kalır | `lib.rs:59` | Accepted | Oracle admin değişimi mevcut tasarımda yok |
| F-09 | Info | `max_skew` yalnızca artıran işlemleri sınırlar; azaltma/tasfiye |skew|'i `max_skew` üstüne çıkarabilir (üst sınır `max_oi`) | `engine.rs:174-177` | Accepted (bilinçli: çıkışlar hep mümkün) | Fuzz I5 `max_oi` ile doğrulanır |
| F-10 | Info | Trader kârı havuz bakiyesiyle sınırlı (`apply_cash`); fazlası ödenmez | `engine.rs:51-56` | Accepted | Havuz iflası = kâr kırpılır, LP zararı sınırlı |
| F-11 | Info | `feed_id` ilk gelen alır (herkes `initialize_feed` çağırabilir); sahte feed ile market yalnızca o feed'in admin'i oluşturabilir | `oracle lib.rs:215-230`, `perp lib.rs:368` | Accepted | Arayüz oracle config adresini sabitlemeli |
| F-12 | Info | `resume_feed` timelock'suz (tek admin imzası); round hesapları kapatılmıyor (kira kilitli) | `oracle lib.rs:205` | Accepted | Admin multisig |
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
| R-04 | Low | LP cooldown pay transferiyle atlanır (F-05'in kanıtı); R-02 ile birleşince LP tarafı da sandviçlenir | `perp lib.rs:289-300` | Open (F-05 kabulü yeniden değerlendirilmeli) | `poc_lp_cooldown_bypass_via_share_transfer` | — |
| R-05 | Low | `pause` tasfiyeyi de durdurur → kötü borç birikir (F-04'ün kanıtı + tasfiye boyutu) | `perp lib.rs:188` | Open (F-04 kabulüne ek) | `poc_pause_locks_all_exits` | — |
| R-06 | Low (şüphe) | `validate_params` `max_oi`'yi `skew_scale`'e bağlamıyor; azaltmalarla |skew| ≫ `skew_scale/2` olursa `fill_price` `num ≤ 0` ile `MathOverflow` döner → bazı pozisyonlar kapatılamaz | `engine.rs:22-45`, `math.rs:50-64` | Şüphe (PoC yazılmadı) | — | — |
| R-07 | Low (şüphe) | Funding "gap atlama" yalnızca halted/stale iken biri sync çağırırsa olur; çağrılmazsa tüm boşluk için güncel skew/fiyatla funding birikir | `perp lib.rs:20-28`, `engine.rs:69-90` | Şüphe | — | — |
| R-08 | Low | Publisher `assertDevnet`: küme `SOLANA_CLUSTER` ile kendi beyanı; RPC kontrolü yalnızca "mainnet/testnet" alt dizgesi (ör. özel mainnet RPC URL'si geçer) | `publisher/src/env.ts:6-12` | Open | — | — |
| R-09 | Info | Tüm yayıncılar tek kaynak (FRED) kullanır: M-of-N anahtar yedekliliği sağlar, veri yedekliliği sağlamaz (ortak mod hatası → R-01) | `publisher/src/source.ts`, `index.ts` | Open | — | — |
| R-10 | Info | Yayıncı, göndermeden önce zincirdeki son değerle sapma kontrolü yapmıyor; kaynak glitch'i devre kesiciyi tetikler | `publisher/src/oracle.ts:40-88` | Open | — | — |
| R-11 | Info | Kullanıcı kendi pozisyonunu tasfiye eşiğinde kendisi kapatarak tasfiye ücretinden kaçınır; keeper teşviki zayıflar | `engine.rs:219-242` vs `311-329` | Şüphe (mantıksal, PoC yok) | — | — |
| R-12 | Info | `MIN_TIMELOCK_SECS = 60`: prod'da 48 saat zorlayan bir alt sınır yok (feed başına kurucu seçer); `resume_feed` timelock'suz (F-12) | `oracle logic.rs:9` | Open | — | — |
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
