//! Real-download integration test for the NSH CLI toolchain.
//!
//! Ignored by default: it downloads the ~85 MiB official tarball. Run it
//! explicitly (`cargo test -p arpia-engine --test nsh_toolchain -- --ignored`)
//! when the pinned NSH version or digests change. PLAN.md §10 P1-U.3.

use std::cell::Cell;

use arpia_engine::infra::toolchain::{
    NSH_TOOLCHAIN_MARKER, NshCliArch, ensure_nsh_toolchain, nsh_bin,
};

#[test]
#[ignore = "downloads the real ~85 MiB NSH CLI tarball for the host architecture"]
fn downloads_and_caches_real_nsh_toolchain() {
    let arch = NshCliArch::current().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let downloaded = Cell::new(0_u64);
    let reported_total = Cell::new(None);

    let toolchain = ensure_nsh_toolchain(temp.path(), arch, |bytes, total| {
        downloaded.set(bytes);
        reported_total.set(total);
    })
    .unwrap();

    assert!(nsh_bin(&toolchain).is_file());
    assert!(temp.path().join(NSH_TOOLCHAIN_MARKER).is_file());
    assert!(downloaded.get() > 1_000_000);
    if let Some(total) = reported_total.get() {
        assert_eq!(downloaded.get(), total);
    }
    eprintln!(
        "NSH CLI {} downloaded: {} bytes",
        arch.as_str(),
        downloaded.get()
    );

    let cached = ensure_nsh_toolchain(temp.path(), arch, |_, _| {
        panic!("a cached toolchain must not download or report progress");
    })
    .unwrap();
    assert_eq!(cached, toolchain);
}
