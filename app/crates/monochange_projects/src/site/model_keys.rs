//! How a page shows a stored AI model key, and the form that adds one.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_shared::ModelKeySummary;
use monochange_shared::ModelProvider;

use super::forms;
use super::forms::Outcome;
use super::forms::Submit;
use super::icons;
use crate::server_fns::model_keys::ModelKeyInput;

const MONTHS: [&str; 12] = [
	"January",
	"February",
	"March",
	"April",
	"May",
	"June",
	"July",
	"August",
	"September",
	"October",
	"November",
	"December",
];

/// A readable form of the UTC RFC 3339 timestamps the server sends, such as
/// "1 June 2026, 12:00 UTC". Anything else is shown as it was sent.
fn readable_timestamp(timestamp: &str) -> Option<String> {
	let (date, time) = timestamp.strip_suffix('Z')?.split_once('T')?;
	let mut parts = date.splitn(3, '-');
	let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
	let month = MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?;
	let day = day.parse::<u8>().ok()?;
	let minutes = time.get(..5)?;
	Some(format!("{day} {month} {year}, {minutes} UTC"))
}

/// Tells keys apart in control names: labels needn't be unique.
#[must_use]
pub fn key_subject(key: &ModelKeySummary) -> String {
	format!("{} ending in {}", key.label, key.key_hint)
}

/// The stored key's last characters, all that is left of it on screen.
#[must_use]
pub fn hint(hint: &str) -> HtmlElement {
	html::span()
		.class("model-key-hint")
		.child(html::span().class("sr-only").text("key ending in "))
		.child(html::span().attr("aria-hidden", "true").text("••••"))
		.text(hint)
}

/// What a stored key is for: its provider, model, ending and last use.
#[must_use]
pub fn meta(key: &ModelKeySummary) -> HtmlNode {
	let used = html::span().class("model-key-used");
	let used = match key.last_used_at.as_deref().filter(|time| !time.is_empty()) {
		None => used.text("Not used yet"),
		Some(time) => {
			used.text("Last used ").child(
				html::time()
					.attr("datetime", time)
					.attr("title", time)
					.text(readable_timestamp(time).unwrap_or_else(|| time.to_owned())),
			)
		}
	};
	let about = html::p()
		.text(format!("{} · ", key.provider.display_name()))
		.child(html::code().text(&*key.model))
		.text(" · ")
		.child(hint(&key.key_hint))
		.text(" · ")
		.child(used);
	let address = key
		.base_url
		.as_deref()
		.map(|url| html::p().child(html::code().text(url)));

	HtmlNode::fragment([about.into()].into_iter().chain(address.map(Into::into)))
}

/// Sends one tiny request to the key's provider, and shows whether the key
/// worked or why it didn't. The answer renews the element called `part`.
#[must_use]
pub fn test(
	key: &ModelKeySummary,
	action: String,
	part: &str,
	outcome: Option<&Outcome>,
) -> HtmlNode {
	let form = forms::post(action, part).child(forms::submit(Submit {
		class: "button button-quiet button-compact",
		label: "Test",
		pending: "Testing…",
		subject: &key_subject(key),
	}));
	let passed = outcome.and_then(|outcome| outcome.as_deref().ok());
	let failed = outcome.and_then(|outcome| outcome.as_ref().err());
	let result = html::div()
		.class("model-key-result")
		.child(forms::notice(passed))
		.child(forms::failure(failed.map(String::as_str)));

	HtmlNode::fragment([form.into(), result.into()])
}

/// The fields that describe a new key, then `submit`. `prefix` keeps the ids
/// of several forms on one page apart. `draft` fills the fields in, apart from
/// the key itself, which a page never repeats.
#[must_use]
pub fn fields(prefix: &str, draft: &ModelKeyInput, submit: HtmlElement) -> HtmlNode {
	let provider = ModelProvider::parse(&draft.provider).unwrap_or(ModelProvider::OpenRouter);
	let id = |field: &str| format!("{prefix}-{field}");
	let field = |id: String, name: &str, input: HtmlElement| {
		html::label()
			.class("field")
			.attr("for", &*id)
			.child(html::span().text(name))
			.child(input.id(id).attr("autocomplete", "off"))
	};
	let text_hint = |id: String, text: &str| html::p().class("field-hint").id(id).text(text);
	let label = html::input()
		.attr("type", "text")
		.attr("name", "label")
		.bool_attr("required", true)
		.attr("maxlength", "100")
		.attr("placeholder", "e.g. CI OpenRouter key")
		.attr("aria-describedby", id("label-hint"))
		.attr("value", &*draft.label);
	let base_url = html::input()
		.attr("type", "url")
		.attr("name", "base_url")
		.attr("placeholder", "https://api.example.com/v1")
		.attr("value", &*draft.base_url);
	let model = html::input()
		.attr("type", "text")
		.attr("name", "model")
		.bool_attr("required", true)
		.attr("maxlength", "200")
		.attr("autocapitalize", "off")
		.attr("spellcheck", "false")
		.attr(
			"placeholder",
			format!("e.g. {}", provider.model_placeholder()),
		)
		.attr("value", &*draft.model);
	let api_key = html::input()
		.attr("type", "password")
		.attr("name", "api_key")
		.bool_attr("required", true)
		.attr("minlength", "12")
		.attr("aria-describedby", id("api-key-hint"));

	HtmlNode::fragment([
		field(id("label"), "Label", label).into(),
		text_hint(id("label-hint"), "Only to recognize the key here.").into(),
		provider_field(id("provider"), provider).into(),
		// The stylesheet shows it for the provider that needs it.
		field(id("base-url"), "Base URL", base_url)
			.class("model-key-base-url")
			.into(),
		field(id("model"), "Model", model).into(),
		field(id("api-key"), "API key", api_key).into(),
		text_hint(
			id("api-key-hint"),
			"Encrypted when you save. It can't be shown again, so keep your own copy.",
		)
		.into(),
		submit.into(),
	])
}

fn provider_field(id: String, selected: ModelProvider) -> HtmlElement {
	let options = ModelProvider::ALL.map(|provider| {
		html::option()
			.attr("value", provider.as_str())
			.attr("data-model", provider.model_placeholder())
			.bool_attr("data-base-url", provider.requires_base_url())
			.bool_attr("selected", provider == selected)
			.text(provider.display_name())
	});

	html::label()
		.class("field model-key-provider")
		.attr("for", &*id)
		.child(html::span().text("Provider"))
		.child(
			html::select()
				.id(id)
				.attr("name", "provider")
				.children(options),
		)
		.child(icons::chevron())
}

/// A key as a choice in a menu. The ending tells keys apart, so it comes
/// first when the label already names the provider.
#[must_use]
pub fn option_label(key: &ModelKeySummary) -> String {
	let provider = key.provider.display_name();

	if key.label.to_lowercase().contains(&provider.to_lowercase()) {
		format!("{} (ends {})", key.label, key.key_hint)
	} else {
		format!("{} ({provider}, ends {})", key.label, key.key_hint)
	}
}

#[cfg(test)]
#[path = "__tests__/model_keys_tests.rs"]
mod tests;
