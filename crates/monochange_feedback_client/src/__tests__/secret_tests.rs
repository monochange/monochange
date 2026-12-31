use super::*;

const TOKEN: &str = "mcfs.7.abc.def";

#[test]
fn a_secret_prints_as_redacted_and_only_expose_returns_it() {
	let secret = Secret::new(TOKEN);

	assert_eq!(format!("{secret:?}"), "[redacted]");
	assert_eq!(format!("{secret:#?}"), "[redacted]");
	assert_eq!(secret.expose(), TOKEN);
	assert_eq!(
		format!("{:?}", Session::new(TOKEN, 9)),
		"Session { token: [redacted], expires_at: Some(9) }"
	);
}

#[test]
fn a_host_may_answer_with_a_session_or_a_bare_token() {
	let read = |body: &str| Session::from_json(body.as_bytes()).unwrap();

	assert_eq!(
		read(r#"{"token": "mcfs.7.abc.def", "expires_at": 1793740000}"#),
		Session::new(TOKEN, 1_793_740_000),
	);
	assert_eq!(
		read(r#"{"token": "mcfs.7.abc.def", "expires_at": 1793740000.5, "user": 1}"#),
		Session::new(TOKEN, 1_793_740_000),
	);

	for body in [r#""mcfs.7.abc.def""#, r#"{"token": "mcfs.7.abc.def"}"#] {
		let session = read(body).activate(1_000).unwrap();
		assert!(session.is_fresh(1_569));
		assert!(!session.is_fresh(1_570));
	}
}

#[test]
fn a_malformed_session_is_refused_without_quoting_it() {
	for body in [
		r#"["mcfs.7.abc.def"]"#,
		"mcfs.7.abc.def",
		r#"{"token": ["mcfs.7.abc.def"]}"#,
	] {
		let error = Session::from_json(body.as_bytes()).unwrap_err();
		assert_eq!(
			error.to_string(),
			"the host returned an invalid feedback session"
		);
		assert!(!format!("{error:?}").contains("mcfs"));
	}
}

#[test]
fn a_token_that_could_break_a_header_is_refused() {
	for token in ["", "two words", "line\r\nX-Evil: 1", "tokén"] {
		assert_eq!(
			Session::new(token, 100).activate(1).err(),
			Some(FeedbackError::Session),
			"{token:?}"
		);
	}
}
