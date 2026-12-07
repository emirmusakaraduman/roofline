# Roofline — Zincir Üstü Konut Vadeli İşlemleri (Onchain Housing Perps)

> Proje adı: **Roofline**. Program, paket ve arayüz adlarında bu isim kullanılır.

Bu dosya Claude Code için ana talimattır. Her oturumda önce bunu oku. Fazları sırayla yap; bir fazın
"Kabul kriterleri" sağlanmadan sonrakine geçme. Her fazın sonunda `PROGRESS.md` dosyasını güncelle.

## 1. Ürün özeti

Bir metropol konut endeksine bağlı, süresiz (perpetual) vadeli işlem piyasası; Solana devnet üzerinde.

- **Short tarafı:** Ev sahibi, yerel fiyat düşüşüne karşı korunur (hedge).
- **Long tarafı:** Ev için birikim yapan kişi, henüz giremediği piyasanın fiyat hareketine maruz kalır.
- **Karşı taraf:** Bir likidite havuzu (LP vault). Order book yok.
- Teminat: devnet USDC (projeye ait test mint'i; SPL Token, Token-2022 değil).

Kapsam dışı: mainnet, gerçek para, KYC, mobil uygulama.

## 2. Repo yapısı

```
/programs/roofline_oracle      # Anchor: çok imzacılı endeks oracle'ı
/programs/roofline_perp      # Anchor: perp piyasası + LP vault
/publisher                  # TypeScript: endeks verisini çekip oracle'a imzalı gönderen servis
/app                        # Next.js + @solana/wallet-adapter arayüz
/tests                      # Entegrasyon testleri (anchor test / LiteSVM)
/fuzz                       # Trident fuzz testleri
/audit                      # AUDIT.md + araç çıktıları
CLAUDE.md, PROGRESS.md, README.md
```

Cargo `[profile.release]` içinde `overflow-checks = true` zorunlu.

## 3. Endeks verisi

- Varsayılan endeks: S&P CoreLogic Case-Shiller, New York metro (FRED serisi `NYXRSA`).
  Alternatif olarak config ile TCMB EVDS İstanbul Konut Fiyat Endeksi seçilebilsin.
- Endeks **aylık** yayınlanır ve ~2 ay gecikmelidir. Tasarım bunu hesaba katmalı:
  oracle bir "dönem" (YYYYMM) için tek bir değer tutar; perp fiyatı gün içinde piyasa dengesizliğiyle
  (skew) oluşur, funding fiyatı endekse doğru çeker.
- Değerler zincirde `u64`, 1e6 ölçekli sabit nokta (ör. 312.45 → 312_450_000).

## 4. `roofline_oracle` programı — merkeziyetsiz (M-of-N) oracle

Neden kendi oracle'ımız: Switchboard Eylül 2026'da kapandı; Pyth/RedStone'da konut endeksi akışı yok.
Oracle'ı **arayüz arkasına** al ki ileride Pyth/RedStone'a geçiş tek bir modül değişikliği olsun
(`roofline_perp` yalnızca `OracleView { value, period, published_ts, status }` okur).

### Hesaplar
- `OracleConfig` (PDA `["config", feed_id]`): `admin` (multisig adresi), `publishers: [Pubkey; ≤7]`,
  `threshold` (M), `max_round_deviation_bps` (yayıncılar arası izinli sapma, varsayılan 50 bps),
  `max_period_change_bps` (bir dönemden diğerine izinli değişim, varsayılan 500 bps),
  `max_staleness_secs` (varsayılan 75 gün), `pending_config_change` + `timelock_secs` (varsayılan 48 saat; devnette demo için 60 sn ile config'lenebilir).
- `Round` (PDA `["round", feed_id, period]`): yayıncı başına gönderim, `finalized`, `median`.
- `FeedState` (PDA `["feed", feed_id]`): son kesinleşmiş `value`, `period`, `published_ts`, `status` (Active / Stale / Halted).

### Talimatlar
- `submit(period, value)`: yalnızca kayıtlı yayıncı imzalayabilir; yayıncı başına dönemde bir kez;
  `period` son kesinleşmiş dönemden büyük olmalı.
- `finalize(period)`: herkes çağırabilir. ≥M gönderim varsa medyanı al; medyandan
  `max_round_deviation_bps` fazla sapan gönderimleri at; kalan sayı <M ise kesinleştirme.
  Önceki döneme göre değişim `max_period_change_bps` üstündeyse `status = Halted` (devre kesici).
- `propose_config_change` / `execute_config_change`: yayıncı ekleme/çıkarma, eşik değişimi; timelock zorunlu.
- `admin` bir Squads multisig olmalı (devnette kurulum scripti `scripts/setup-multisig.ts`).

### Yayıncı servisi (`/publisher`)
- Her yayıncı **kendi API anahtarı ve kendi keypair'i** ile bağımsız çalışır (demo: 3 yayıncı, eşik 2).
- Kaynaktan çeker → doğrular (boş/NaN/negatif değer yok) → `submit` gönderir → mümkünse `finalize`.
- Anahtarlar yalnızca `.env` içinde; `.env` asla commit edilmez, `.env.example` eklenir.

## 5. `roofline_perp` programı

### Fiyatlama (Synthetix v2 tarzı, oracle'a çapalı skew primi)
- `skew = long_OI - short_OI` (endeks birimi cinsinden)
- `mark = index * (1 + skew / skew_scale)`; işlem fiyatı işlem öncesi/sonrası skew'in ortalamasıyla.
- Funding hızı skew ile orantılı: `funding_rate += (skew / skew_scale) * max_funding_velocity * dt`.
  Biriken funding, pozisyon başına `last_funding_index` ile hesaplanır.

### Hesaplar
- `Market` (PDA `["market", feed_id]`): parametreler, OI'ler, funding birikimi, `paused`, `vault`.
- `Position` (PDA `["position", market, owner]`): `size` (i64, + long / − short), `entry_price`,
  `collateral`, `last_funding_index`.
- `LpVault` + LP payı mint'i (PDA'lar).

### Talimatlar
`deposit_collateral`, `withdraw_collateral`, `open_or_modify_position`, `close_position`,
`liquidate` (herkes çağırabilir, keeper ödülü), `lp_deposit`, `lp_withdraw`, `settle_funding`,
`set_paused` (yalnızca admin multisig).

### Risk parametreleri (varsayılanlar)
- Maks kaldıraç 3x; başlangıç teminatı %33, bakım teminatı %15; tasfiye ücreti %2 (yarısı keeper'a).
- Piyasa başına maks OI ve maks skew limiti.
- Oracle `Stale` veya `Halted` ise: yeni pozisyon / pozisyon büyütme yasak, yalnızca azaltma ve kapatma (reduce-only).
- LP çekimine bekleme süresi (cooldown) — oracle güncellemesinin önünden çekim yapılmasını engellemek için.

### Matematik kuralları
- Tüm aritmetik `checked_*` veya `i128` ara değerlerle; `unwrap()` yok, özel hata kodları var.
- Yuvarlama her zaman protokol lehine (kullanıcıya ödenen aşağı, kullanıcıdan alınan yukarı).

## 6. Güvenlik gereksinimleri (kod yazarken uygulanacak)

- Tüm hesaplar Anchor kısıtlarıyla doğrulanır: `has_one`, `seeds` + saklanmış `bump`, `Signer`,
  `token::mint`, `token::authority`, `Program<'info, Token>`. `UncheckedAccount` yalnızca gerekçeli yorumla.
- Mint ve vault hesapları market'e bağlı; başka mint ile teminat yatırılamaz.
- Yeniden başlatma (re-init) engellenir; `init_if_needed` kullanılmaz.
- Hesap kapatma `close = ...` ile; kapatılmış hesap tekrar kullanılamaz.
- Keyfi CPI yok; çağrılan program kimlikleri sabit.
- Oracle değeri okunurken `feed` PDA'sı ve `status` kontrol edilir; stale değerle fiyatlama yapılmaz.
- Program upgrade authority deploy sonrası multisig'e devredilir.
- Gizli anahtar, seed phrase, API key repoda olmaz.

## 7. Test ve güvenlik denetimi

> Not: Bu bir **iç denetimdir**, bağımsız profesyonel denetimin yerini tutmaz. README ve arayüzde
> "Denetlenmemiş — yalnızca devnet" uyarısı bulunur. Mainnet öncesi bağımsız denetim firması şart.

1. **Birim testleri** (Rust): fiyat, funding, teminat, tasfiye matematiği; sınır değerler (0, maks, taşma).
2. **Entegrasyon testleri**: tam akış (LP yatır → long/short aç → oracle yeni dönem → funding → tasfiye → kapat → LP çek).
3. **Negatif testler** (her biri ayrı test): yanlış imzacı, sahte oracle hesabı, sahte mint, başka kullanıcının
   pozisyonu, stale/halted oracle'da pozisyon büyütme, yayıncının aynı döneme iki gönderimi,
   eşik altında finalize, timelock dolmadan config değişimi, pause sırasında işlem.
4. **Fuzz testleri** (Trident): rastgele işlem dizileri. İnvariantlar:
   - vault bakiyesi ≥ tüm kullanıcı teminatları + LP payı değeri − gerçekleşmemiş kâr toplamı tutarlılığı
   - hiçbir işlem dizisi LP'den teminatsız fon çekemez
   - `long_OI` ve `short_OI` pozisyonların toplamına eşit
5. **Statik araçlar**: `cargo clippy -- -D warnings`, `cargo audit`, `cargo test`, `anchor test`.
6. **Bağımsız inceleme turu**: Kodu yazan oturumdan **ayrı, temiz bir Claude Code oturumu** `/security-review`
   ve manuel inceleme yapar; Solana'ya özgü kontrol listesi: eksik signer/owner kontrolü, PDA çakışması,
   tip karışıklığı (account confusion), aritmetik taşma, yuvarlama istismarı, oracle manipülasyonu,
   tasfiye kenar durumları, yeniden giriş benzeri CPI sorunları, hesap kapatma/yeniden canlandırma.
7. **Çıktı**: `/audit/AUDIT.md` — her bulgu için önem derecesi (Critical/High/Medium/Low/Info),
   açıklama, etkilenen dosya:satır, düzeltme commit'i, durum. Critical ve High bulgu açıkken demo yapılmaz.

## 8. Arayüz (`/app`)

- Phantom / Solflare bağlantısı (wallet-adapter), devnet.
- Sayfalar: **İşlem** (endeks grafiği, mark fiyat, funding, long/short formu, pozisyonum, tasfiye fiyatı),
  **Likidite** (LP yatır/çek, havuz kullanımı), **Oracle** (yayıncılar, son dönem, gönderimler, durum, staleness).
- İki senaryo kartı: "Ev sahibiyim, korunmak istiyorum" → short önerisi; "Ev için biriktiriyorum" → long önerisi.
- Devnet USDC faucet butonu (yalnızca test mint'i).
- Her sayfada "Denetlenmemiş — yalnızca devnet, gerçek para değil" uyarısı.

## 9. Fazlar ve kabul kriterleri

| Faz | İş | Kabul kriterleri |
|---|---|---|
| 0 | Repo iskeleti, Anchor workspace, test mint, `.env.example` | `anchor build` geçer |
| 1 | `roofline_oracle` + birim/negatif testler | Tüm oracle testleri yeşil |
| 2 | `/publisher` servisi, 3 yayıncı, devnet deploy | Devnette gerçek endeks değeriyle kesinleşmiş bir dönem |
| 3 | `roofline_perp` + LP vault + testler | Entegrasyon akışı ve negatif testler yeşil |
| 4 | Fuzz testleri + statik araçlar | Fuzz 10 dk hatasız; clippy/audit temiz |
| 5 | Temiz oturumda güvenlik incelemesi, düzeltmeler, `AUDIT.md` | Açık Critical/High yok |
| 6 | Arayüz | Cüzdanla devnette uçtan uca işlem |
| 7 | README, mimari diyagram, 2 dk demo senaryosu | Yeni biri README'den kurup çalıştırabilir |

Zaman sıkışırsa kesilecekler (bu sırayla): LP cooldown → Oracle sayfası görselleri → TCMB kaynağı →
Squads yerine 2-of-3 basit multisig. **Kesilmeyecekler:** M-of-N oracle, checked math, negatif testler, AUDIT.md.

## 10. Çalışma kuralları

- Her faz sonunda `PROGRESS.md`: ne yapıldı, ne kaldı, bilinen sorunlar.
- Testi geçmeyen kodu "tamam" diye işaretleme.
- Belirsiz bir tasarım kararında en güvenli seçeneği al ve `PROGRESS.md`'ye not düş.
- Devnet dışında hiçbir ağa deploy etme.
