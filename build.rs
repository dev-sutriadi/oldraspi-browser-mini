//! Kompilasi mesin JavaScript QuickJS-ng (C) dan jembatannya.

fn main() {
    println!("cargo:rerun-if-changed=vendor/quickjs");
    println!("cargo:rerun-if-changed=src/js/glue.c");
    let mut b = cc::Build::new();
    // Atomics/SharedArrayBuffer antar-utas tidak disediakan (dan butuh instruksi yang tidak ada di ARMv6).
    b.define("__STDC_NO_ATOMICS__", "1");
    b.include("vendor/quickjs").define("_GNU_SOURCE", None).define("NDEBUG", None).std("gnu11").opt_level_str("2").warnings(false);
    for f in ["quickjs.c", "libregexp.c", "libunicode.c", "dtoa.c"] {
        b.file(format!("vendor/quickjs/{f}"));
    }
    b.file("src/js/glue.c");
    b.compile("rbquickjs");
}
