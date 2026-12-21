use goosic_shell_support::bridge::{observer_script, observer_script_for, ObserverTarget};

#[test]
fn webkit_target_preserves_default_observer() {
    let token = "\"; alert(1); \"";
    assert_eq!(
        observer_script(token, 42, "abcdefghijk"),
        observer_script_for(token, 42, "abcdefghijk", ObserverTarget::WebKit)
    );
}

#[test]
fn wry_target_uses_ipc_and_preserves_payload_and_escaping() {
    let token = "\"; alert(1); \"";
    let script = observer_script_for(token, 42, "abcdefghijk", ObserverTarget::Wry);
    assert!(script.contains("!window.ipc?.postMessage"));
    assert!(script.contains("window.ipc.postMessage(JSON.stringify({"));
    assert!(!script.contains("window.webkit"));
    assert!(script.contains("isAdvertisement: advertisement"));
    assert!(script.contains("videoId: advertisement ? requestedVideoId : actualVideoId"));
    assert!(script.contains(r#"const token = "\"; alert(1); \"";"#));
}
