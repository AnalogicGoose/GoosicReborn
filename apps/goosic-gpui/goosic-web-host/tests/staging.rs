use goosic_web_host::protocol::{Command, Event, StagedAccount};
use serde_json::json;
use uuid::Uuid;

#[test]
fn only_project_a_completed_official_login() {
    let account = Uuid::new_v4();
    let profile = Uuid::new_v4();
    let metadata = br#"{"displayName":"Alice","channel":"@example","cookie":"secret","avatarUrl":"https://yt3.ggpht.com/a=s88"}"#;
    let complete = |origin| StagedAccount::from_completion(account, profile, metadata, origin);
    assert!(complete("https://other.example").is_none());
    let origin = "https://music.youtube.com/";
    assert!(StagedAccount::from_completion(
        account,
        profile,
        br#"{"displayName":"Alice"}"#,
        origin
    )
    .is_none());
    let event = Event::Staged {
        request_id: 1.try_into().unwrap(),
        account: complete(origin).unwrap(),
    };
    let wire = serde_json::to_value(event).unwrap();
    assert_eq!(
        wire,
        json!({"event":"login.staged","requestId":1,"account":{
            "accountId":account.to_string(),"webkitProfileId":profile.to_string(),"displayName":"Alice","avatarUrl":"https://yt3.ggpht.com/a=s88"
        }})
    );
    let decoded: Event = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), wire);
    let mut bad = wire.clone();
    bad["account"]["cookie"] = json!("secret");
    assert!(serde_json::from_value::<Event>(bad).is_err());
    let mut bad = wire.clone();
    bad["account"]["avatarUrl"] = json!("https://other.example/a");
    assert!(serde_json::from_value::<Event>(bad).is_err());
    for id in [
        account,
        Uuid::nil(),
        goosic_shell_support::bridge::GUEST_PROFILE_ID,
    ] {
        let mut bad = wire.clone();
        bad["account"]["webkitProfileId"] = json!(id.to_string());
        assert!(serde_json::from_value::<Event>(bad).is_err());
    }
}

#[test]
fn commit_only_names_the_pending_request() {
    let wire = json!({"command":"login.commit","requestId":7});
    let command: Command = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(command).unwrap(), wire);
    assert!(serde_json::from_value::<Command>(
        json!({"command":"login.commit","requestId":7,"profile":"other"})
    )
    .is_err());
}
