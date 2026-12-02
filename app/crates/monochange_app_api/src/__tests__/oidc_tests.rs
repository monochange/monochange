//! Untrusted key identifiers must never determine the JWKS fetch rate.

#![allow(clippy::disallowed_methods)]

use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use httpmock::Method::GET;
use httpmock::MockServer;
use rstest::rstest;

use super::JWKS_CACHE_TTL;
use super::JWKS_MAX_BYTES;
use super::JWKS_REQUEST_TIMEOUT;
use super::OidcError;
use super::OidcVerifier;

fn jwks() -> serde_json::Value {
	serde_json::json!({
		"keys": [{
			"kty": "RSA",
			"kid": "known-key",
			"use": "sig",
			"alg": "RS256",
			"n": "AQ",
			"e": "AQAB",
		}],
	})
}

fn token_with_kid(kid: &str) -> String {
	let header = serde_json::json!({"alg": "RS256", "kid": kid});
	format!("{}.e30.AA", URL_SAFE_NO_PAD.encode(header.to_string()))
}

fn verifier(server: &MockServer) -> OidcVerifier {
	OidcVerifier::new("monochange.dev").with_jwks_url(&server.url("/jwks"))
}

#[tokio::test]
async fn fresh_cache_rejects_distinct_unknown_key_ids_without_provider_calls() {
	let server = MockServer::start_async().await;
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.json_body(jwks());
		})
		.await;
	let verifier = verifier(&server);
	verifier.jwk_for_kid("known-key").await.unwrap();

	for index in 0..32 {
		assert!(matches!(
			verifier
				.verify(&token_with_kid(&format!("unknown-{index}")))
				.await,
			Err(OidcError::NoMatchingKey),
		));
	}

	provider.assert_calls_async(1).await;
}

#[tokio::test]
async fn newly_published_key_waits_for_fresh_cache_expiry() {
	let server = MockServer::start_async().await;
	let original = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.json_body(jwks());
		})
		.await;
	let verifier = verifier(&server);
	verifier.jwk_for_kid("known-key").await.unwrap();
	original.assert_calls_async(1).await;
	original.delete_async().await;
	let mut rotated = jwks();
	*rotated.pointer_mut("/keys/0/kid").unwrap() = serde_json::json!("rotated-key");
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.json_body(rotated);
		})
		.await;

	assert!(matches!(
		verifier.jwk_for_kid("rotated-key").await,
		Err(OidcError::NoMatchingKey)
	));
	provider.assert_calls_async(0).await;
	verifier
		.cache
		.lock()
		.await
		.document
		.as_mut()
		.unwrap()
		.fetched_at = Instant::now().checked_sub(JWKS_CACHE_TTL).unwrap();

	let key = verifier.jwk_for_kid("rotated-key").await.unwrap();
	assert_eq!(key.common.key_id.as_deref(), Some("rotated-key"));
	assert!(matches!(
		verifier.jwk_for_kid("known-key").await,
		Err(OidcError::NoMatchingKey)
	));
	provider.assert_calls_async(1).await;
}

#[tokio::test]
async fn concurrent_cold_cache_requests_share_one_provider_call() {
	let server = MockServer::start_async().await;
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.delay(Duration::from_millis(50)).json_body(jwks());
		})
		.await;
	let verifier = Arc::new(verifier(&server));
	let mut requests = tokio::task::JoinSet::new();

	for _ in 0..16 {
		let verifier = Arc::clone(&verifier);
		requests.spawn(async move { verifier.jwk_for_kid("known-key").await });
	}

	while let Some(result) = requests.join_next().await {
		assert!(result.unwrap().is_ok());
	}

	provider.assert_calls_async(1).await;
}

#[tokio::test]
async fn concurrent_unknown_key_ids_share_one_provider_call() {
	let server = MockServer::start_async().await;
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.delay(Duration::from_millis(50))
				.json_body(serde_json::json!({"keys": []}));
		})
		.await;
	let verifier = Arc::new(verifier(&server));
	let mut requests = tokio::task::JoinSet::new();

	for index in 0..16 {
		let verifier = Arc::clone(&verifier);
		requests.spawn(async move { verifier.jwk_for_kid(&format!("unknown-{index}")).await });
	}

	while let Some(result) = requests.join_next().await {
		assert!(matches!(result.unwrap(), Err(OidcError::NoMatchingKey)));
	}

	provider.assert_calls_async(1).await;
}

#[tokio::test]
async fn failed_refresh_cannot_be_retried_for_each_untrusted_key_id() {
	let server = MockServer::start_async().await;
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.status(503).body("provider unavailable");
		})
		.await;
	let verifier = verifier(&server);

	for index in 0..16 {
		assert!(
			verifier
				.jwk_for_kid(&format!("unknown-{index}"))
				.await
				.is_err()
		);
	}

	provider.assert_calls_async(1).await;
}

#[tokio::test]
async fn concurrent_failed_requests_share_one_provider_call() {
	let server = MockServer::start_async().await;
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.delay(Duration::from_millis(50)).status(503);
		})
		.await;
	let verifier = Arc::new(verifier(&server));
	let mut requests = tokio::task::JoinSet::new();

	for index in 0..16 {
		let verifier = Arc::clone(&verifier);
		requests.spawn(async move { verifier.jwk_for_kid(&format!("unknown-{index}")).await });
	}

	while let Some(result) = requests.join_next().await {
		assert!(result.unwrap().is_err());
	}

	provider.assert_calls_async(1).await;
}

#[tokio::test]
async fn concurrent_expired_cache_requests_share_one_refresh() {
	let server = MockServer::start_async().await;
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.delay(Duration::from_millis(50)).json_body(jwks());
		})
		.await;
	let verifier = Arc::new(verifier(&server));
	verifier.jwk_for_kid("known-key").await.unwrap();
	verifier
		.cache
		.lock()
		.await
		.document
		.as_mut()
		.unwrap()
		.fetched_at = Instant::now().checked_sub(JWKS_CACHE_TTL).unwrap();
	let mut requests = tokio::task::JoinSet::new();

	for index in 0..16 {
		let verifier = Arc::clone(&verifier);
		requests.spawn(async move { verifier.jwk_for_kid(&format!("unknown-{index}")).await });
	}

	while let Some(result) = requests.join_next().await {
		assert!(matches!(result.unwrap(), Err(OidcError::NoMatchingKey)));
	}

	provider.assert_calls_async(2).await;
}

#[tokio::test]
async fn provider_error_preserves_last_good_keys_without_accepting_expired_keys() {
	let server = MockServer::start_async().await;
	let healthy = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.json_body(jwks());
		})
		.await;
	let verifier = verifier(&server);
	verifier.jwk_for_kid("known-key").await.unwrap();
	healthy.delete_async().await;
	let failed = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.status(503).json_body(jwks());
		})
		.await;
	let expired_at = Instant::now().checked_sub(JWKS_CACHE_TTL).unwrap();
	verifier
		.cache
		.lock()
		.await
		.document
		.as_mut()
		.unwrap()
		.fetched_at = expired_at;

	assert!(matches!(
		verifier.jwk_for_kid("known-key").await,
		Err(OidcError::Jwks(error)) if error.status() == Some(reqwest::StatusCode::SERVICE_UNAVAILABLE),
	));
	assert!(matches!(
		verifier.jwk_for_kid("known-key").await,
		Err(OidcError::RefreshBackoff)
	));
	let cache = verifier.cache.lock().await;
	let document = cache.document.as_ref().unwrap();
	assert!(document.keys_by_kid.contains_key("known-key"));
	assert_eq!(document.fetched_at, expired_at);
	drop(cache);
	failed.assert_calls_async(1).await;
}

#[tokio::test]
async fn refresh_recovers_after_the_failure_deadline() {
	let server = MockServer::start_async().await;
	let failed = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.status(503);
		})
		.await;
	let verifier = verifier(&server);
	assert!(verifier.jwk_for_kid("known-key").await.is_err());
	failed.delete_async().await;
	let healthy = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.json_body(jwks());
		})
		.await;
	verifier.cache.lock().await.retry_after =
		Some(Instant::now().checked_sub(Duration::from_secs(1)).unwrap());

	verifier.jwk_for_kid("known-key").await.unwrap();
	verifier.jwk_for_kid("known-key").await.unwrap();
	healthy.assert_calls_async(1).await;
}

#[rstest]
#[case(JWKS_MAX_BYTES, true)]
#[case(JWKS_MAX_BYTES + 1, false)]
#[tokio::test]
async fn response_size_is_bounded_before_json_parsing(#[case] size: usize, #[case] accepted: bool) {
	let server = MockServer::start_async().await;
	let mut body = jwks().to_string();
	body.push_str(&" ".repeat(size - body.len()));
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.body(body);
		})
		.await;
	let verifier = verifier(&server);
	let result = verifier.jwk_for_kid("known-key").await;

	if accepted {
		assert!(result.is_ok());
	} else {
		assert!(matches!(result, Err(OidcError::JwksTooLarge)));
		assert!(matches!(
			verifier.jwk_for_kid("known-key").await,
			Err(OidcError::RefreshBackoff)
		));
	}

	provider.assert_calls_async(1).await;
}

#[tokio::test]
async fn invalid_json_uses_the_failure_deadline() {
	let server = MockServer::start_async().await;
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.body("not JSON");
		})
		.await;
	let verifier = verifier(&server);

	assert!(matches!(
		verifier.jwk_for_kid("known-key").await,
		Err(OidcError::InvalidJwks(_))
	));
	assert!(matches!(
		verifier.jwk_for_kid("unknown-key").await,
		Err(OidcError::RefreshBackoff)
	));
	provider.assert_calls_async(1).await;
}

#[tokio::test]
async fn timed_out_refresh_uses_the_failure_deadline() {
	let server = MockServer::start_async().await;
	let provider = server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.delay(JWKS_REQUEST_TIMEOUT * 2).json_body(jwks());
		})
		.await;
	let verifier = verifier(&server);

	assert!(matches!(
		verifier.jwk_for_kid("known-key").await,
		Err(OidcError::Jwks(error)) if error.is_timeout(),
	));
	assert!(matches!(
		verifier.jwk_for_kid("unknown-key").await,
		Err(OidcError::RefreshBackoff)
	));
	provider.assert_calls_async(1).await;
}

#[tokio::test]
async fn cancelled_refresh_keeps_the_failure_deadline() {
	let server = MockServer::start_async().await;
	server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.delay(Duration::from_secs(2)).json_body(jwks());
		})
		.await;
	let verifier = verifier(&server);

	assert!(
		tokio::time::timeout(
			Duration::from_millis(100),
			verifier.jwk_for_kid("known-key")
		)
		.await
		.is_err()
	);
	assert!(matches!(
		verifier.jwk_for_kid("unknown-key").await,
		Err(OidcError::RefreshBackoff)
	));
}

#[tokio::test]
async fn verify_rejects_tokens_missing_required_repository_claims() {
	use jsonwebtoken::Algorithm;
	use jsonwebtoken::EncodingKey;
	use jsonwebtoken::Header;
	use jsonwebtoken::encode;
	use rsa::RsaPrivateKey;
	use rsa::pkcs1::EncodeRsaPrivateKey;
	use rsa::rand_core::OsRng;
	use rsa::traits::PublicKeyParts;

	let private = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
	let der = private.to_pkcs1_der().unwrap().as_bytes().to_vec();
	let n = URL_SAFE_NO_PAD.encode(private.n().to_bytes_be());
	let e = URL_SAFE_NO_PAD.encode(private.e().to_bytes_be());
	let jwks_doc = serde_json::json!({
		"keys": [{
			"kty": "RSA",
			"kid": "claims-test-key",
			"use": "sig",
			"alg": "RS256",
			"n": n,
			"e": e,
		}]
	});

	let server = MockServer::start_async().await;
	server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.json_body(jwks_doc);
		})
		.await;
	let verifier = verifier(&server);
	let now = chrono::Utc::now().timestamp();

	let sign = |claims: serde_json::Value| {
		encode(
			&Header {
				alg: Algorithm::RS256,
				kid: Some("claims-test-key".to_owned()),
				..Default::default()
			},
			&claims,
			&EncodingKey::from_rsa_der(&der),
		)
		.unwrap()
	};

	// Complete token succeeds.
	let valid = sign(serde_json::json!({
		"iss": super::GITHUB_ACTIONS_ISSUER,
		"aud": "monochange.dev",
		"exp": now + 300,
		"nbf": now - 10,
		"repository": "acme/service",
		"repository_id": "90002",
		"repository_owner": "acme",
		"repository_owner_id": "5001",
	}));
	let claims = verifier.verify(&valid).await.unwrap();
	assert_eq!(claims.repository, "acme/service");
	assert_eq!(claims.repository_id, "90002");
	assert_eq!(claims.repository_owner, "acme");
	assert_eq!(claims.repository_owner_id, "5001");
	assert_eq!(claims.numeric_repository_owner_id(), Some(5001));

	// Missing repository, repository_id, repository_owner, repository_owner_id,
	// and non-string repository_id/repository_owner_id must all be rejected.
	for (case_name, claims) in [
		(
			"missing repository",
			serde_json::json!({
				"iss": super::GITHUB_ACTIONS_ISSUER,
				"aud": "monochange.dev",
				"exp": now + 300,
				"nbf": now - 10,
				"repository_id": "90002",
				"repository_owner": "acme",
				"repository_owner_id": "5001",
			}),
		),
		(
			"missing repository_id",
			serde_json::json!({
				"iss": super::GITHUB_ACTIONS_ISSUER,
				"aud": "monochange.dev",
				"exp": now + 300,
				"nbf": now - 10,
				"repository": "acme/service",
				"repository_owner": "acme",
				"repository_owner_id": "5001",
			}),
		),
		(
			"missing repository_owner",
			serde_json::json!({
				"iss": super::GITHUB_ACTIONS_ISSUER,
				"aud": "monochange.dev",
				"exp": now + 300,
				"nbf": now - 10,
				"repository": "acme/service",
				"repository_id": "90002",
				"repository_owner_id": "5001",
			}),
		),
		(
			"missing repository_owner_id",
			serde_json::json!({
				"iss": super::GITHUB_ACTIONS_ISSUER,
				"aud": "monochange.dev",
				"exp": now + 300,
				"nbf": now - 10,
				"repository": "acme/service",
				"repository_id": "90002",
				"repository_owner": "acme",
			}),
		),
		(
			"numeric repository_id instead of string",
			serde_json::json!({
				"iss": super::GITHUB_ACTIONS_ISSUER,
				"aud": "monochange.dev",
				"exp": now + 300,
				"nbf": now - 10,
				"repository": "acme/service",
				"repository_id": 90002,
				"repository_owner": "acme",
				"repository_owner_id": "5001",
			}),
		),
		(
			"numeric repository_owner_id instead of string",
			serde_json::json!({
				"iss": super::GITHUB_ACTIONS_ISSUER,
				"aud": "monochange.dev",
				"exp": now + 300,
				"nbf": now - 10,
				"repository": "acme/service",
				"repository_id": "90002",
				"repository_owner": "acme",
				"repository_owner_id": 5001,
			}),
		),
	] {
		let token = sign(claims);
		assert!(
			matches!(verifier.verify(&token).await, Err(OidcError::Validation(_))),
			"expected validation rejection for {case_name}"
		);
	}
}

#[tokio::test]
async fn verify_and_verify_with_audience_require_exp_nbf_iss_and_string_aud() {
	use jsonwebtoken::Algorithm;
	use jsonwebtoken::EncodingKey;
	use jsonwebtoken::Header;
	use jsonwebtoken::encode;
	use rsa::RsaPrivateKey;
	use rsa::pkcs1::EncodeRsaPrivateKey;
	use rsa::rand_core::OsRng;
	use rsa::traits::PublicKeyParts;

	let private = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
	let der = private.to_pkcs1_der().unwrap().as_bytes().to_vec();
	let n = URL_SAFE_NO_PAD.encode(private.n().to_bytes_be());
	let e = URL_SAFE_NO_PAD.encode(private.e().to_bytes_be());
	let jwks_doc = serde_json::json!({
		"keys": [{
			"kty": "RSA",
			"kid": "spec-claims-key",
			"use": "sig",
			"alg": "RS256",
			"n": n,
			"e": e,
		}],
	});

	let server = MockServer::start_async().await;
	server
		.mock_async(|when, then| {
			when.method(GET).path("/jwks");
			then.json_body(jwks_doc);
		})
		.await;
	let verifier = verifier(&server);
	let now = chrono::Utc::now().timestamp();

	let sign = |claims: serde_json::Value| {
		encode(
			&Header {
				alg: Algorithm::RS256,
				kid: Some("spec-claims-key".to_owned()),
				..Default::default()
			},
			&claims,
			&EncodingKey::from_rsa_der(&der),
		)
		.unwrap()
	};

	let base_claims = |aud: &str| {
		serde_json::json!({
			"iss": super::GITHUB_ACTIONS_ISSUER,
			"aud": aud,
			"exp": now + 300,
			"nbf": now - 10,
			"repository": "acme/service",
			"repository_id": "90002",
			"repository_owner": "acme",
			"repository_owner_id": "5001",
		})
	};

	// Valid tokens pass on both `verify` (release audience) and
	// `verify_with_audience` (CI decide audience).
	let release_valid = sign(base_claims("monochange.dev"));
	assert_eq!(
		verifier.verify(&release_valid).await.unwrap().repository,
		"acme/service"
	);
	let decide_valid = sign(base_claims(super::CI_DECIDE_AUDIENCE));
	assert_eq!(
		verifier
			.verify_with_audience(&decide_valid, super::CI_DECIDE_AUDIENCE)
			.await
			.unwrap()
			.numeric_repository_id(),
		Some(90002)
	);

	// Test every required spec claim omission and non-string aud/iss against
	// BOTH `verify` (release audience) and `verify_with_audience` (decide audience).
	for (aud, use_default_verify) in [("monochange.dev", true), (super::CI_DECIDE_AUDIENCE, false)]
	{
		let mut missing_exp = base_claims(aud);
		missing_exp.as_object_mut().unwrap().remove("exp");

		let mut missing_nbf = base_claims(aud);
		missing_nbf.as_object_mut().unwrap().remove("nbf");

		let mut missing_iss = base_claims(aud);
		missing_iss.as_object_mut().unwrap().remove("iss");

		let mut missing_aud = base_claims(aud);
		missing_aud.as_object_mut().unwrap().remove("aud");

		let mut numeric_aud = base_claims(aud);
		numeric_aud["aud"] = serde_json::json!(12345);

		let mut numeric_iss = base_claims(aud);
		numeric_iss["iss"] = serde_json::json!(12345);

		let mut array_iss = base_claims(aud);
		array_iss["iss"] = serde_json::json!([super::GITHUB_ACTIONS_ISSUER]);

		let mut multi_array_iss = base_claims(aud);
		multi_array_iss["iss"] =
			serde_json::json!([super::GITHUB_ACTIONS_ISSUER, "https://other.example"]);

		let mut wrong_array_aud = base_claims(aud);
		wrong_array_aud["aud"] = serde_json::json!(["https://other.example"]);

		for (label, claims) in [
			("missing exp", missing_exp),
			("missing nbf", missing_nbf),
			("missing iss", missing_iss),
			("missing aud", missing_aud),
			("numeric aud", numeric_aud),
			("numeric iss", numeric_iss),
			("array iss", array_iss),
			("multi-element array iss", multi_array_iss),
			("array aud without expected audience", wrong_array_aud),
		] {
			let token = sign(claims);
			let result = if use_default_verify {
				verifier.verify(&token).await
			} else {
				verifier.verify_with_audience(&token, aud).await
			};
			assert!(
				matches!(result, Err(OidcError::Validation(_))),
				"expected OidcError::Validation for {label} (aud={aud}), got {result:?}"
			);
		}

		// Valid RFC 7519 `aud` array containing the expected audience still passes.
		let mut valid_array_aud = base_claims(aud);
		valid_array_aud["aud"] = serde_json::json!(["https://other.example", aud]);
		let valid_array_aud_token = sign(valid_array_aud);
		let verified = if use_default_verify {
			verifier.verify(&valid_array_aud_token).await.unwrap()
		} else {
			verifier
				.verify_with_audience(&valid_array_aud_token, aud)
				.await
				.unwrap()
		};
		assert_eq!(verified.iss, super::GITHUB_ACTIONS_ISSUER);
	}
}
