# Fuzz testleri

Trident harness'ı `trident-tests/` altındadır (Trident'in varsayılan dizini; `Trident.toml` oradadır).
Harness: `trident-tests/fuzz_0/test_fuzz.rs`.

Çalıştırma (WSL/Linux, `anchor build -p roofline_perp` sonrası):

    cd trident-tests && cargo build --release --bin fuzz_0 && FUZZ_STATS=1 target/release/fuzz_0
