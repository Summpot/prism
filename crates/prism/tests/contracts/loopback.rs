use prism_native::prism::tunnel::client::{
    loopback_ip_for_service_index, service_index_for_loopback_ip,
};

#[test]
fn catalog_addresses_match_the_desktop_and_route_back_to_the_same_index() {
    let fixtures: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../../../tests/contracts/loopback.json")).unwrap();
    for row in fixtures {
        let index = row["index"].as_u64().unwrap() as usize;
        let ip = loopback_ip_for_service_index(index);
        assert_eq!(ip.map(|ip| ip.to_string()).as_deref(), row["ip"].as_str());
        if let Some(ip) = ip {
            assert_eq!(service_index_for_loopback_ip(ip), Some(index));
        }
    }
}
