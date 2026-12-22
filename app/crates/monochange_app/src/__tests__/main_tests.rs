use std::net::SocketAddr;

use rstest::rstest;

#[rstest]
#[case::local(&[], "127.0.0.1:3000")]
#[case::platform_port(&[("PORT", "8080")], "0.0.0.0:8080")]
#[case::started_by_leptoskit(&[("LEPTOSKIT_SITE_ADDR", "127.0.0.1:4100")], "127.0.0.1:4100")]
#[case::started_by_an_older_image(&[("LEPTOS_SITE_ADDR", "0.0.0.0:3000")], "0.0.0.0:3000")]
#[case::port_wins(&[("PORT", "8080"), ("LEPTOSKIT_SITE_ADDR", "127.0.0.1:4100")], "0.0.0.0:8080")]
#[case::unusable_values(&[("PORT", "http"), ("LEPTOSKIT_SITE_ADDR", "localhost")], "127.0.0.1:3000")]
fn the_server_listens_where_the_environment_says(
	#[case] env: &[(&str, &str)],
	#[case] expected: &str,
) {
	let address = super::address(|key| {
		env.iter()
			.find(|(name, _)| *name == key)
			.map(|(_, value)| (*value).to_owned())
	});

	assert_eq!(address, expected.parse::<SocketAddr>().unwrap());
}
