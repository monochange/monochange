//! Encryption at rest for secrets stored in the app database.
//!
//! A database file disclosure must not hand out live credentials, so GitHub
//! OAuth tokens and user/organization AI model keys are sealed with
//! AES-256-GCM under a key the deployment configures as `TOKEN_ENCRYPTION_KEY`.
//! Each secret class carries a distinct AAD via [`VaultPurpose`] so a
//! ciphertext from one table cannot be replayed as another kind of secret.
//! Sealed values carry the `v1:` prefix followed by the base64 nonce and
//! ciphertext.

#[cfg(test)]
#[path = "__tests__/token_vault_tests.rs"]
mod tests;

use aes_gcm::Aes256Gcm;
use aes_gcm::Nonce;
use aes_gcm::aead::Aead;
use aes_gcm::aead::AeadCore;
use aes_gcm::aead::KeyInit;
use aes_gcm::aead::Payload;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use monochange_app_db::DbError;
use monochange_app_db::DbPool;
use monochange_app_db::sql;
use sha2::Digest;
use sha2::Sha256;
use thiserror::Error;
use zeroize::Zeroize;
use zeroize::Zeroizing;

/// Prefix on every value sealed by this vault version.
pub const SEALED_PREFIX: &str = "v1:";

/// Length of the AES-GCM nonce in sealed values.
const NONCE_LENGTH: usize = 12;

/// Bind sealed GitHub OAuth tokens to this vault domain.
const GITHUB_TOKEN_AAD: &[u8] = b"monochange_app token vault v1";

/// Bind sealed AI model API keys to their own vault domain so a GitHub-token
/// ciphertext cannot unseal as a model key and vice versa.
const MODEL_KEY_AAD: &[u8] = b"monochange_app model key v1";

/// Secret class bound into the AES-GCM AAD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultPurpose {
	/// GitHub OAuth user access and refresh tokens stored on `users`.
	GitHubToken,
	/// User- or organization-supplied AI provider API keys stored on `model_keys`.
	ModelKey,
}

impl VaultPurpose {
	const fn aad(self) -> &'static [u8] {
		match self {
			Self::GitHubToken => GITHUB_TOKEN_AAD,
			Self::ModelKey => MODEL_KEY_AAD,
		}
	}

	const fn allows_legacy_plaintext(self) -> bool {
		matches!(self, Self::GitHubToken)
	}
}

/// Failures raised while opening the vault or unsealing a stored value.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TokenVaultError {
	#[error("token encryption key is empty; set TOKEN_ENCRYPTION_KEY before starting the server")]
	EmptyKey,
	#[error("stored secret has an unreadable `{SEALED_PREFIX}` value")]
	Malformed,
	#[error(
		"stored secret could not be unsealed; it was written under a different TOKEN_ENCRYPTION_KEY or purpose"
	)]
	Unseal,
}

/// Seals and opens sensitive database values under domain-separated AADs.
#[derive(Clone)]
pub struct TokenVault {
	cipher: Aes256Gcm,
}

impl std::fmt::Debug for TokenVault {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter.debug_struct("TokenVault").finish_non_exhaustive()
	}
}

impl TokenVault {
	/// Derive the vault key from the configured secret.
	///
	/// Any non-empty string is accepted: the SHA-256 digest of the secret is
	/// the AES-256 key, so development defaults and generated values work
	/// without a fixed-length encoding.
	pub fn new(secret: &str) -> Result<Self, TokenVaultError> {
		if secret.is_empty() {
			return Err(TokenVaultError::EmptyKey);
		}

		let mut digest = Sha256::digest(secret.as_bytes());
		let cipher = Aes256Gcm::new(&digest);
		digest.zeroize();

		Ok(Self { cipher })
	}

	/// Seal a GitHub OAuth token for storage.
	pub fn seal(&self, token: &str) -> String {
		self.seal_with_purpose(token, VaultPurpose::GitHubToken)
	}

	/// Seal a secret under an explicit [`VaultPurpose`] AAD. The nonce is fresh
	/// for every call, so the same secret seals to a different value each time.
	pub fn seal_with_purpose(&self, plaintext: &str, purpose: VaultPurpose) -> String {
		let nonce = Aes256Gcm::generate_nonce(&mut aes_gcm::aead::OsRng);
		let ciphertext = self
			.cipher
			.encrypt(
				&nonce,
				Payload {
					msg: plaintext.as_bytes(),
					aad: purpose.aad(),
				},
			)
			.unwrap_or_else(|error| panic!("AES-GCM encryption is infallible: {error}"));
		format!(
			"{SEALED_PREFIX}{}:{}",
			STANDARD.encode(nonce),
			STANDARD.encode(ciphertext)
		)
	}

	/// Open a stored GitHub OAuth token value.
	///
	/// Values without the [`SEALED_PREFIX`] are rows written before the vault
	/// existed; they are returned unchanged and replaced the next time the
	/// token is refreshed.
	pub fn open(&self, stored: &str) -> Result<String, TokenVaultError> {
		self.open_with_purpose(stored, VaultPurpose::GitHubToken)
			.map(|secret| (*secret).clone())
	}

	/// Open a stored secret under an explicit [`VaultPurpose`] AAD, returning a
	/// [`Zeroizing`] buffer that wipes the plaintext on drop.
	///
	/// Only [`VaultPurpose::GitHubToken`] allows unprefixed legacy rows;
	/// [`VaultPurpose::ModelKey`] always requires a valid sealed ciphertext.
	pub fn open_with_purpose(
		&self,
		stored: &str,
		purpose: VaultPurpose,
	) -> Result<Zeroizing<String>, TokenVaultError> {
		let Some(sealed) = stored.strip_prefix(SEALED_PREFIX) else {
			if purpose.allows_legacy_plaintext() {
				return Ok(Zeroizing::new(stored.to_string()));
			}
			return Err(TokenVaultError::Malformed);
		};

		let (nonce, ciphertext) = sealed.split_once(':').ok_or(TokenVaultError::Malformed)?;
		let nonce = STANDARD
			.decode(nonce)
			.map_err(|_| TokenVaultError::Malformed)?;
		let ciphertext = STANDARD
			.decode(ciphertext)
			.map_err(|_| TokenVaultError::Malformed)?;
		let nonce: [u8; NONCE_LENGTH] = nonce.try_into().map_err(|_| TokenVaultError::Malformed)?;
		let plaintext = self
			.cipher
			.decrypt(
				&Nonce::from(nonce),
				Payload {
					msg: &ciphertext,
					aad: purpose.aad(),
				},
			)
			.map_err(|_| TokenVaultError::Unseal)?;
		match String::from_utf8(plaintext) {
			Ok(secret) => Ok(Zeroizing::new(secret)),
			Err(error) => {
				let mut bytes = error.into_bytes();
				bytes.zeroize();
				Err(TokenVaultError::Malformed)
			}
		}
	}

	/// Whether a stored value is sealed by this vault.
	#[must_use]
	pub fn is_sealed(stored: &str) -> bool {
		stored.starts_with(SEALED_PREFIX)
	}
}

/// A failed import check must stop startup before any worker accepts work.
#[derive(Debug, Error)]
pub enum ImportError {
	#[error("unable to read imported credentials")]
	Database(#[from] DbError),
	#[error(transparent)]
	Vault(#[from] TokenVaultError),
}

impl TokenVault {
	/// Verify every imported credential without contacting GitHub or a model
	/// provider. Page by primary key to bound memory on large installations.
	pub async fn verify_import(&self, pool: &DbPool) -> Result<(), ImportError> {
		for (query, purpose) in [
			(
				"SELECT id, github_access_token FROM users WHERE id > ? ORDER BY id LIMIT 256",
				VaultPurpose::GitHubToken,
			),
			(
				"SELECT id, github_refresh_token FROM users WHERE id > ? AND github_refresh_token IS NOT NULL ORDER BY id LIMIT 256",
				VaultPurpose::GitHubToken,
			),
			(
				"SELECT id, sealed_api_key FROM model_keys WHERE id > ? ORDER BY id LIMIT 256",
				VaultPurpose::ModelKey,
			),
		] {
			let mut cursor = i64::MIN;

			loop {
				let records = sql::query(query)
					.bind(cursor)
					.all::<(i64, String)>(pool)
					.await?;

				if records.is_empty() {
					break;
				}

				for (id, value) in records {
					self.open_with_purpose(&value, purpose)?;
					cursor = id;
				}
			}
		}
		Ok(())
	}
}
