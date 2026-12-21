//! Links the library's `pthread` keys to `src/thread_slots.rs`.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    for call in [
        "pthread_key_create",
        "pthread_key_delete",
        "pthread_getspecific",
        "pthread_setspecific",
    ] {
        println!("cargo::rustc-link-arg-cdylib=-Wl,--wrap={call}");
    }
}
