//! Exercise the real entry point without registering a protocol or opening a
//! window. The test stands in for the running desktop and receives its mail.
use std::{
    ffi::OsString,
    hash::{Hash, Hasher},
    process::Command,
    sync::mpsc,
    time::Duration,
};

use cpui_desktop::{Acquired, SingleInstance};

#[test]
fn another_process_delivers_deep_links_before_touching_storage() {
    let work = tempfile::tempdir().unwrap();
    let mut hash = std::hash::DefaultHasher::new();
    work.path().hash(&mut hash);
    let id = format!("xyz.prism.desktop.{:x}", hash.finish());
    let Acquired::Held(instance) = SingleInstance::acquire_with(&id, ["first"]).unwrap() else {
        panic!()
    };
    let (send, receive) = mpsc::channel();
    instance.wake_with(cpui::Waker::new(move || {
        let _ = send.send(());
    }));
    let links = [
        OsString::from("prism://relay:7000?name=我的%20Studio&fake_lan=0"),
        OsString::from("prism://auth/github/callback?state=Test#code=a%2Bb"),
    ];
    let mut child = Command::new(env!("CARGO_BIN_EXE_prism-gui"))
        .env("PRISM_GUI_WORKDIR", work.path())
        .env_remove("PRISM_RESTART_PID")
        .args(&links)
        .spawn()
        .unwrap();
    if receive.recv_timeout(Duration::from_secs(10)).is_err() {
        let _ = child.kill();
        panic!("no activation from second instance ({:?})", child.wait());
    }
    assert!(child.wait().unwrap().success());
    let activation = instance.activations().next().unwrap();
    assert_eq!(activation.args(), links);
    assert!(instance.activations().next().is_none());
    assert_eq!(work.path().read_dir().unwrap().count(), 0);
}
