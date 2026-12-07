# Faz 5 — Bağımsız güvenlik incelemesi: temiz oturum brief'i

> Bu dosyayı **kodu yazan oturumdan ayrı, yeni bir Claude Code oturumunda** kullan
> (repo kökünde `claude` başlat; önceki konuşmayı DEVRALMA). Amaç: yazarın varsayımlarından bağımsız bakış.

## Başlangıç istemi (yeni oturuma yapıştır)

```
Bu repo (Roofline: Solana devnet konut endeksi perp piyasası) için bağımsız güvenlik incelemesi yapıyorsun.
Kodu sen yazmadın. Önce CLAUDE.md §4–§7 ve audit/REVIEW_BRIEF.md oku; PROGRESS.md'yi OKUMA
(yazarın savunmalarına önyargı olmasın), kodu bitirdikten sonra karşılaştırma için aç.

1) /security-review çalıştır.
2) Aşağıdaki Solana kontrol listesini programs/roofline_oracle ve programs/roofline_perp üzerinde
   satır satır elle uygula. Her şüpheyi mümkünse tests/ içinde çalışan bir PoC testiyle doğrula
   (LiteSVM; tests/perp.rs ve tests/oracle.rs örnek). Kanıtlanamayanı "şüphe" diye işaretle.
3) Bulguları audit/AUDIT.md'ye yaz (format aşağıda). Düzeltme YAPMA; yalnızca bulgu + önerilen çözüm.
   Düzeltmeleri kodu yazan oturum yapacak; sen sonra her düzeltmeyi yeniden doğrularsın.
4) Hiçbir ağa deploy etme, anahtar/.env dosyalarını (keys/, .env*) açma.
```

## Kapsam

| Dosya | Not |
|---|---|
| `programs/roofline_oracle/src/{lib,state,logic,errors}.rs` | M-of-N oracle, devre kesici, timelock'lu config |
| `programs/roofline_perp/src/{lib,engine,math,state,errors}.rs` | piyasa, pozisyon, LP vault, tasfiye |
| `publisher/src/*` | imzalı gönderim servisi (sır yönetimi, girdi doğrulama) |
| `Cargo.toml`, `Cargo.lock`, `Anchor.toml` | overflow-checks, bağımlılıklar |

Kapsam dışı: `app/` (Faz 6'da yazılacak), `trident-tests/` (test kodu).

## Kontrol listesi (CLAUDE.md §7.6)

- Eksik signer / owner / `has_one` kontrolü; her `UncheckedAccount` ve `AccountInfo` kullanımı
- PDA çakışması ve seed tasarımı (market PDA'sı oracle config'den türetiliyor: squatting / yeniden oluşturma)
- Tip karışıklığı (account confusion): oracle hesaplarının sahibi/discriminator'ı, CPI-bağımsız okuma
- Aritmetik taşma, i64/i128/u128 dönüşümleri, `as` cast'leri, sıfıra bölme
- Yuvarlama istismarı: dust pozisyon, tekrarlı küçük işlemlerle yuvarlama kazancı, LP pay enflasyonu (ilk yatırımcı)
- Oracle manipülasyonu: yayıncı çoğunluğu, medyan/sapma mantığı, devre kesici atlatma, `resume_feed`, dönem sıralaması, stale mantığı
- Tasfiye kenar durumları: kötü borç, funding ile birlikte tasfiye, keeper ödülü, kendi kendini tasfiye, sıfır teminat
- Yeniden giriş benzeri CPI sorunları, keyfi CPI, token program kimliği sabit mi
- Hesap kapatma / yeniden canlandırma (`close_position_account`, tekrar `init_position`)
- Pause / admin yetkileri: kilitlenme riski, tek anahtarlı admin, upgrade authority
- Vault bağışı / donation attack, vault ve mint bağlama
- LP: cooldown atlatma (LP payı transfer edilebilir SPL token), rezerv kontrolü, çekimde kullanıcı kârı
- Ekonomik saldırılar: skew/funding manipülasyonu, oracle güncellemesi öncesi sandviç, aynı bloktaki aç-kapat
- Publisher: `.env` / keypair sızıntısı, kaynaktan gelen değerlerin doğrulanması, tekrar gönderim

## Yazarın açıkça beyan ettiği varsayımlar (doğrula, kabul etme)

1. Muhasebe değişmezi `vault.amount == total_collateral + lp_assets` her başarılı talimattan sonra korunur.
2. Pozisyon artırma/yön değiştirme yalnızca oracle `Active` iken mümkün; azaltma/kapatma her durumda; tasfiye yalnızca `Active`.
3. `max_skew` yalnızca pozisyon büyüten işlemleri sınırlar; azaltma/tasfiye |skew|'i aşırtabilir (tasarım).
4. Kullanıcı zararı teminatla sınırlı; fazlası LP'de kötü borç.
5. Pause çıkışları da durdurur (güven varsayımı).
6. Oracle `Stale` durumu `FeedState::view` içinde zamandan türetilir (zincirde saklanmaz).
7. Birim, entegrasyon ve 10 dk Trident fuzz'ı (7 değişmez) geçti: bu, kapsamın dışında kalan şeyleri **kanıtlamaz**.

## Çıktı formatı — `audit/AUDIT.md`

Her bulgu için bir tablo satırı + ayrıntı bölümü:

| ID | Önem (Critical/High/Medium/Low/Info) | Başlık | Dosya:satır | Durum (Open/Fixed/Accepted) | Düzeltme commit'i |
|---|---|---|---|---|---|

Ayrıntı: açıklama, istismar senaryosu (mümkünse PoC test adı), etki, önerilen düzeltme.
Üstte: kapsam, araçlar (`/security-review`, clippy, `cargo audit`), sınırlamalar,
"**Bu bir iç denetimdir, bağımsız profesyonel denetimin yerini tutmaz**" uyarısı.

Önceden bilinenler (yeniden doğrula ve kayda geçir):
- `cargo audit` RUSTSEC-2026-0620 (curve25519-dalek 4.1.3), `anchor-spl → spl-token-2022` geçişli; kabul gerekçesi: kod yolu kullanılmıyor, SBF'de AVX-512 yok.
- Admin şu an tek anahtar; upgrade authority deployer'da (Faz 7 öncesi multisig'e devredilecek).
- LP payı transfer edilebilir (cooldown atlatılabilir); tahakkuk etmiş ama settle edilmemiş funding LP değerlemesinde yok.

## Kabul kriteri

`AUDIT.md`'de **açık Critical/High yok**. Her düzeltmeden sonra: `cargo test --workspace --lib`,
LiteSVM entegrasyon testleri (`tests/`), `cargo clippy --workspace --all-targets -- -D warnings`
ve fuzz yeniden temiz.

## Yerel ortam notları

- Derleme/test WSL Ubuntu'da (Windows'ta yalnızca Node var). `cargo update` ÇALIŞTIRMA (kilit dosyası SBF
  araç zinciri için özenle sabitlendi; `blake3` 1.8.2, MSRV 1.84).
- Entegrasyon testleri `target/deploy/*.so` ister: önce `anchor build`.
