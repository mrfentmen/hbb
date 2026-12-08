//! Origin discriminator parity for cron relay deliveries (`batch-2 row 18`).
//!
//! Upstream: `cron/scheduler_delivery_origin.py` and
//! `tests/cron/test_cron_relay_dm_origin_user_id.py` at a6d60ed. The cold-send
//! end-to-end case lives in the gateway transport lane; this crate owns the
//! metadata contract that transport consumes.

use hermes_cron::delivery_origin::{stamp_origin_discriminators, DeliveryOrigin};
use serde_json::{json, Map, Value};

const DM_USER: &str = "861704526";
const SCOPE_ID: &str = "T0AAAA111";

fn origin_target_relay() -> DeliveryOrigin {
    DeliveryOrigin {
        origin_target: true,
        scope_id: Some(SCOPE_ID.to_owned()),
        user_id: Some(DM_USER.to_owned()),
        is_relay: true,
    }
}

#[test]
fn origin_discriminators_ride_relay_route_and_media_metadata() {
    let mut route = Map::new();
    route.insert("job_id".to_owned(), json!("job-1"));
    let mut media = Map::new();
    media.insert("notify".to_owned(), json!(true));

    stamp_origin_discriminators(&origin_target_relay(), &mut route, &mut media);

    for metadata in [&route, &media] {
        assert_eq!(metadata["user_id"], json!(DM_USER));
        assert_eq!(metadata["scope_id"], json!(SCOPE_ID));
    }
    assert_eq!(route["job_id"], json!("job-1"));
    assert_eq!(media["notify"], json!(true));
}

#[test]
fn no_user_id_off_the_relay_or_for_fan_out_targets() {
    let mut native_route = Map::new();
    let mut native_media = Map::new();
    let native = DeliveryOrigin {
        is_relay: false,
        ..origin_target_relay()
    };
    stamp_origin_discriminators(&native, &mut native_route, &mut native_media);
    assert!(native_route.contains_key("scope_id"));
    assert!(native_media.contains_key("scope_id"));
    assert!(!native_route.contains_key("user_id"));
    assert!(!native_media.contains_key("user_id"));

    let mut fan_out_route = Map::new();
    let mut fan_out_media = Map::new();
    // `_prepare_target_delivery` resolves origin_user_id only for the origin
    // match (scheduler_delivery.py:1695), so a fan-out recipient carries None.
    let fan_out = DeliveryOrigin {
        origin_target: false,
        user_id: None,
        ..origin_target_relay()
    };
    stamp_origin_discriminators(&fan_out, &mut fan_out_route, &mut fan_out_media);
    assert!(!fan_out_route.contains_key("scope_id"));
    assert!(!fan_out_media.contains_key("scope_id"));
    assert!(!fan_out_route.contains_key("user_id"));
    assert!(!fan_out_media.contains_key("user_id"));
}

#[test]
fn router_and_home_stamping_never_overridden() {
    let mut route = Map::new();
    route.insert(
        "scope_id".to_owned(),
        Value::String("router-scope".to_owned()),
    );
    route.insert(
        "user_id".to_owned(),
        Value::String("router-user".to_owned()),
    );
    let mut media = Map::new();
    media.insert(
        "scope_id".to_owned(),
        Value::String("home-scope".to_owned()),
    );

    stamp_origin_discriminators(&origin_target_relay(), &mut route, &mut media);

    assert_eq!(route["scope_id"], json!("router-scope"));
    assert_eq!(media["scope_id"], json!("home-scope"));
    assert_eq!(route["user_id"], json!("router-user"));
    assert_eq!(media["user_id"], json!(DM_USER));
}

#[test]
fn empty_or_missing_discriminators_are_not_stamped() {
    let mut route = Map::new();
    let mut media = Map::new();
    let empty = DeliveryOrigin {
        scope_id: Some(String::new()),
        user_id: Some(String::new()),
        ..origin_target_relay()
    };
    stamp_origin_discriminators(&empty, &mut route, &mut media);
    assert!(route.is_empty());
    assert!(media.is_empty());

    let missing = DeliveryOrigin {
        scope_id: None,
        user_id: None,
        ..origin_target_relay()
    };
    stamp_origin_discriminators(&missing, &mut route, &mut media);
    assert!(route.is_empty());
    assert!(media.is_empty());
}
