use rstest::rstest;

use super::form_urlencoded_component;

#[rstest]
#[case("web", "web")]
#[case("web app", "web+app")]
#[case("/connect?client=native", "%2Fconnect%3Fclient%3Dnative")]
#[case("A-z_0.9*", "A-z_0.9*")]
#[case("a+b&c", "a%2Bb%26c")]
#[case("é", "%C3%A9")]
#[case("", "")]
fn query_values_are_encoded_like_a_submitted_form(#[case] input: &str, #[case] expected: &str) {
	assert_eq!(form_urlencoded_component(input), expected);
}
