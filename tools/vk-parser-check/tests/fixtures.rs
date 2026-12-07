use vk_parser_check::{mix_parameters, parse_track, parse_tracks};

#[path = "../../../src/voice_intent.rs"]
mod voice_intent;

#[test]
fn parses_recommendations_object_and_skips_unplayable_rows() {
    let response: serde_json::Value =
        serde_json::from_str(include_str!("data/mix_response.json")).unwrap();
    let tracks = parse_tracks(response).unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].title, "Night Drive");
    assert!(tracks[0].access_key.is_empty());
    assert_eq!(tracks[1].owner_id, -42);
}

#[test]
fn parses_legacy_count_prefixed_audio_search() {
    let response: serde_json::Value =
        serde_json::from_str(include_str!("data/search_legacy.json")).unwrap();
    let tracks = parse_tracks(response).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].stable_id(), "vk:123_456");
}

#[test]
fn parses_plain_array_without_dropping_its_first_track() {
    let response: serde_json::Value = serde_json::json!([{
        "owner_id": 9,
        "id": 10,
        "artist": "A",
        "title": "First",
        "duration": 3,
        "url": "https://example.test/first.mp3"
    }]);
    let tracks = parse_tracks(response).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].title, "First");
}

#[test]
fn rejects_direct_track_without_stream_url() {
    let error = parse_track(serde_json::json!({
        "owner_id": 1,
        "id": 2,
        "artist": "A",
        "title": "No URL",
        "duration": 1
    }))
    .unwrap_err();
    assert!(error.contains("no playable audio URL"));
}

#[test]
fn vk_mix_requests_random_server_selected_recommendations() {
    let parameters = mix_parameters(50);
    assert_eq!(
        parameters,
        [
            ("count", "50".into()),
            ("offset", "0".into()),
            ("shuffle", "1".into())
        ]
    );
    assert_eq!(mix_parameters(0)[0].1, "1");
    assert_eq!(mix_parameters(1000)[0].1, "100");
}

#[test]
fn stop_voice_command_releases_audio_and_explicit_pause_stays_paused() {
    use voice_intent::{Intent, intent};

    for phrase in ["хватит", "Алиса, хватит", "стоп", "останови музыку"] {
        assert_eq!(intent(phrase), Some(Intent::Release), "{phrase}");
    }
    for phrase in ["пауза", "поставь на паузу"] {
        assert_eq!(intent(phrase), Some(Intent::Pause), "{phrase}");
    }
}

#[test]
fn like_command_is_not_a_track_search() {
    use voice_intent::{intent, Intent};
    for phrase in ["поставь лайк", "Алиса, поставь лайк", "мне нравится"] {
        assert_eq!(intent(phrase), Some(Intent::Like), "{phrase}");
    }
}
