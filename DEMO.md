# 2 dakikalık demo senaryosu

> Denetlenmemiş — yalnızca devnet, gerçek para değil. Önkoşul: arayüz çalışıyor (`cd app && npm run dev`), Phantom/Solflare devnet'te, cüzdanda biraz devnet SOL.

| Süre | Ekran | Ne yapılır / ne söylenir |
|---|---|---|
| 0:00–0:20 | **İşlem** | "Case-Shiller New York endeksine bağlı süresiz piyasa. Endeks aylık ve ~2 ay gecikmeli; zincirdeki son dönem Eyl 2026 = 351,78. Karşı taraf likidite havuzu, order book yok." Şerit: endeks, mark (skew primi), funding, OI, skew. |
| 0:20–0:35 | **Oracle** | "Değer tek kaynaktan gelmiyor: 3 bağımsız yayıncı, 2-of-3 medyan. Staleness göstergesi: 75 günü aşarsa piyasa yalnızca pozisyon azaltmaya izin verir." |
| 0:35–0:50 | **İşlem** | Cüzdanı bağla → **Test USDC al (1000)**. |
| 0:50–1:20 | **İşlem** | **"Ev sahibiyim, korunmak istiyorum"** kartı → Short, 300 USDC teminat, ~2x. Forma bak: tahmini dolum, ücret, kaldıraç, **tasfiye fiyatı**. **Short aç** → cüzdanda onayla. "Fiyatlar düşerse short kazanır; evin değer kaybını dengeler." Pozisyonum panelinde giriş fiyatı, K/Z, özkaynak, tasfiyeye yakınlık. |
| 1:20–1:35 | **İşlem** | **Pozisyonu kapat**, ardından **Teminat çek → Maks → Çek**. (İsteğe bağlı: "Ev için biriktiriyorum" kartıyla long örneği.) |
| 1:35–2:00 | **Likidite** | "Havuz, trader'ların karşı tarafı." Havuz değeri, pay fiyatı, net maruziyet, kullanım. **Likidite yatır** (örn. 50 USDC); çekim için bekleme süresi (120 sn) sayacı görünür. "Şu an çekersek bekleme süresi uyarısı verir; süre dolunca **Likidite çek**." |

Yedek (cüzdansız): `scripts/e2e-devnet.ts` aynı akışı imzalı betikle koşar ve her adımı yazdırır.
