use monochange_core::HostedSourceAdapter;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;

/// Returns the appropriate hosted source adapter for the given provider.
///
/// # Panics
///
/// Panics if the provider feature is not enabled at compile time.
pub(crate) fn hosted_source_adapter(provider: SourceProvider) -> &'static dyn HostedSourceAdapter {
	match provider {
		#[cfg(feature = "github")]
		SourceProvider::GitHub => &monochange_github::HOSTED_SOURCE_ADAPTER,
		#[cfg(not(feature = "github"))]
		SourceProvider::GitHub => {
			panic!("the `github` feature must be enabled to use GitHub as a source provider")
		}
		#[cfg(feature = "gitlab")]
		SourceProvider::GitLab => &monochange_gitlab::HOSTED_SOURCE_ADAPTER,
		#[cfg(not(feature = "gitlab"))]
		SourceProvider::GitLab => {
			panic!("the `gitlab` feature must be enabled to use GitLab as a source provider")
		}
		#[cfg(feature = "gitea")]
		SourceProvider::Gitea => &monochange_gitea::HOSTED_SOURCE_ADAPTER,
		#[cfg(feature = "forgejo")]
		SourceProvider::Forgejo => &monochange_forgejo::HOSTED_SOURCE_ADAPTER,
		#[cfg(not(feature = "gitea"))]
		SourceProvider::Gitea => {
			panic!("the `gitea` feature must be enabled to use Gitea as a source provider")
		}
		#[cfg(not(feature = "forgejo"))]
		SourceProvider::Forgejo => {
			panic!("the `forgejo` feature must be enabled to use Forgejo as a source provider")
		}
	}
}

pub(crate) fn configured_hosted_source_adapter(
	source: &SourceConfiguration,
) -> &'static dyn HostedSourceAdapter {
	hosted_source_adapter(source.provider)
}

/// Return whether the provider can mark one release as the repository's latest.
#[must_use]
pub(crate) fn supports_latest_release(provider: SourceProvider) -> bool {
	matches!(provider, SourceProvider::GitHub)
}

/// Return whether the provider supports explicitly numbered frozen cut refreshes.
#[must_use]
pub(crate) fn supports_numbered_cut_refresh(provider: SourceProvider) -> bool {
	matches!(provider, SourceProvider::GitHub)
}

/// Return whether published releases name the pull requests of their cohort,
/// which only the hosted GitHub app reads.
#[must_use]
pub(crate) fn supports_release_marker(provider: SourceProvider) -> bool {
	matches!(provider, SourceProvider::GitHub)
}

/// Return whether the provider's workflows get a token that git can log in with.
#[must_use]
pub(crate) fn supports_workflow_token(provider: SourceProvider) -> bool {
	matches!(provider, SourceProvider::GitHub)
}
