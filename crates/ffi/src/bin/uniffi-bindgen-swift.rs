//! Writes the Swift side of the bridge (see `scripts/ios-rust.sh`).

fn main() {
    uniffi::uniffi_bindgen_swift()
}
