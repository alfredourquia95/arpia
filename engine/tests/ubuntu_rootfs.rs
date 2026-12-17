//! Real-download integration test for the Ubuntu Base bootstrap.
//!
//! Ignored by default: it downloads the ~30 MiB official archive. Run it
//! explicitly (`cargo test -p arpia-engine --test ubuntu_rootfs -- --ignored`)
//! when the network path or the published digests change. PLAN.md §10 P1-U.1.

use std::cell::Cell;

use arpia_engine::infra::distro::{UBUNTU_READY_MARKER, UbuntuArch, ensure_ubuntu_rootfs};

#[test]
#[ignore = "downloads the real ~30 MiB Ubuntu Base archive for the host architecture"]
fn downloads_and_caches_real_ubuntu_rootfs() {
    let arch = UbuntuArch::current().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("ubuntu");
    let downloaded = Cell::new(0_u64);
    let reported_total = Cell::new(None);

    let rootfs = ensure_ubuntu_rootfs(&target, arch, |bytes, total| {
        downloaded.set(bytes);
        reported_total.set(total);
    })
    .unwrap();

    assert!(rootfs.join("bin/bash").is_file());
    assert!(rootfs.join(UBUNTU_READY_MARKER).is_file());
    assert!(downloaded.get() > 1_000_000);
    if let Some(total) = reported_total.get() {
        assert_eq!(downloaded.get(), total);
    }
    eprintln!(
        "Ubuntu Base {} downloaded: {} bytes; Content-Length: {:?}",
        arch.as_str(),
        downloaded.get(),
        reported_total.get()
    );

    let cached = ensure_ubuntu_rootfs(&target, arch, |_, _| {
        panic!("a cached rootfs must not download or report progress");
    })
    .unwrap();
    assert_eq!(cached, rootfs);
}
