//! The portal's form for a bug report or an idea.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::RawHtml;
use leptoskit_web::html;
use monochange_app_feedback::FeedbackKind;
use monochange_app_feedback::SimilarItem;
use monochange_app_feedback::submission::MAX_DESCRIPTION_CHARS;
use monochange_projects::markdown::MarkdownFormat;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::icons;

use super::Answer;
use super::Feedback;
use super::Portal;
use super::ROADMAP;
use super::SHARE;
use super::YOURS;
use super::redacted;
use super::roadmap::anchor;
use super::votes;
use crate::site::link;

/// A bug or a lightbulb, matching what was shared.
pub(super) fn kind_icon(kind: FeedbackKind) -> HtmlNode {
	icons::svg(match kind {
		FeedbackKind::BugReport => {
			r#"<svg class="kind-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 9a4 4 0 1 1 8 0v5a4 4 0 0 1-8 0V9Zm4-4V3M9 4l1.5 2M15 4l-1.5 2M4 10h4m8 0h4M4 15h4m8 0h4M12 13v6"></path></svg>"#
		}
		FeedbackKind::FeatureRequest => {
			r#"<svg class="kind-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 18h6m-5 3h4M12 3a6 6 0 0 0-3.6 10.8c.6.5 1 1.2 1 2V16h5.2v-.2c0-.8.4-1.5 1-2A6 6 0 0 0 12 3Z"></path></svg>"#
		}
	})
}

impl Portal<'_> {
	pub(super) fn share(&self) -> HtmlElement {
		// The address names the item, so only one of the visitor's own counts.
		let thanks = match self.answer {
			Answer::Shared(item) if self.snapshot.own.iter().any(|own| own.id == *item) => {
				Some(thanks(item))
			}
			_ => None,
		};
		let content = if self.visitor.is_some() {
			self.share_form()
		} else {
			self.share_gate()
		};

		html::section()
			.id(SHARE)
			.class("portal-panel portal-share")
			.attr("aria-labelledby", "share-title")
			.child(html::h2().id("share-title").text("Share a bug or an idea"))
			.child_opt(thanks)
			.child(content)
	}

	/// Asks a signed-out visitor to continue with GitHub.
	fn share_gate(&self) -> HtmlElement {
		let kind = |kind, name: &str| {
			html::span()
				.child(kind_icon(kind))
				.child(HtmlElement::new("b").text(name))
		};
		let github = icons::svg(
			r#"<svg class="github-mark" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"></path></svg>"#,
		);

		html::div()
			.class("portal-gate")
			.child(
				html::div()
					.class("portal-gate-icons")
					.attr("aria-hidden", "true")
					.child(kind(FeedbackKind::BugReport, "Something's wrong"))
					.child(kind(FeedbackKind::FeatureRequest, "I have an idea")),
			)
			.child(html::p().text("Sign in with GitHub to share, vote, and hear about every step until it ships. One account counts once, and your GitHub name isn't shown on this page."))
			.child(
				link(&self.sign_in(SHARE), "button button-brand", "")
					.child(github)
					.text("Continue with GitHub")
					.child(icons::arrow()),
			)
	}

	fn share_form(&self) -> HtmlElement {
		let nothing = Feedback::default();
		let (draft, failure) = match self.answer {
			Answer::NotShared(draft, reason) => (draft, Some(&**reason)),
			_ => (&nothing, None),
		};
		let choice = |value: &str, kind, name: &str, about: &str, checked| {
			html::label()
				.child(
					html::input()
						.attr("type", "radio")
						.attr("name", "kind")
						.attr("value", value)
						.bool_attr("checked", checked),
				)
				.child(
					html::span()
						.child(kind_icon(kind))
						.child(HtmlElement::new("b").text(name))
						.child(html::small().text(about)),
				)
		};
		let idea = draft.kind == "feature_request";
		let kinds = html::fieldset()
			.class("portal-kind")
			.child(
				html::legend()
					.class("sr-only")
					.text("What are you sharing?"),
			)
			.child(choice(
				"bug_report",
				FeedbackKind::BugReport,
				"Something's wrong",
				"Report a bug",
				!idea,
			))
			.child(choice(
				"feature_request",
				FeedbackKind::FeatureRequest,
				"I have an idea",
				"Suggest a feature",
				idea,
			));
		let note = if self.snapshot.maintains {
			html::p()
				.text("Anything you send here is filed as visitor feedback. Triage it in the ")
				.child(link(
					&self.console(),
					"text-link-inline",
					"feedback console",
				))
				.text(".")
		} else {
			html::p()
				.text("The team reads everything. You'll see each step under ")
				.child(html::strong().text("Yours"))
				.text(".")
		};
		let parts = format!("{SHARE} {YOURS} {ROADMAP}");

		forms::post(format!("{}/share", self.path()), &parts)
			.class("portal-form")
			.child(kinds)
			.child(self.editor(&draft.description))
			.child(
				html::div()
					.attr("data-similar", "")
					.attr("aria-live", "polite"),
			)
			.child(forms::failure(failure))
			.child(
				html::div()
					.class("portal-form-foot")
					.child(note)
					.child(forms::submit(Submit {
						class: "button button-brand",
						label: "Send feedback",
						pending: "Sending…",
						subject: "",
					})),
			)
	}

	/// A Markdown field with a formatting toolbar and a preview, which need the
	/// editor script. The field isn't `required`: the preview hides it, and a
	/// hidden required field would block the form silently, so the answer to
	/// the form says that it was empty.
	fn editor(&self, text: &str) -> HtmlElement {
		let mode = |name: &str, label: &str, pressed: bool| {
			html::button()
				.attr("type", "button")
				.attr("data-mode", name)
				.attr("aria-pressed", pressed.to_string())
				.text(label)
		};
		let tools = MarkdownFormat::TOOLBAR.map(|format| {
			html::button()
				.attr("type", "button")
				.attr("data-format", format.name())
				.attr("title", format.label())
				.attr("aria-label", format.label())
				.child(icons::svg(format.icon()))
		});

		html::div()
			.class("editor")
			.attr("data-editor", self.path())
			.child(
				html::div()
					.class("editor-bar")
					.child(
						html::span()
							.class("editor-label")
							.id("description-label")
							.text("Tell us more"),
					)
					.child(
						html::div()
							.class("editor-tabs")
							.attr("role", "group")
							.attr("aria-label", "Editor mode")
							.attr("data-needs-script", "")
							.child(mode("write", "Write", true))
							.child(mode("preview", "Preview", false)),
					),
			)
			.child(
				html::div()
					.class("editor-toolbar")
					.attr("role", "toolbar")
					.attr("aria-label", "Formatting")
					.attr("data-needs-script", "")
					.children(tools),
			)
			.child(
				html::textarea()
					.attr("name", "description")
					.attr("rows", "7")
					.attr("maxlength", MAX_DESCRIPTION_CHARS.to_string())
					.attr("aria-labelledby", "description-label")
					.attr(
						"placeholder",
						"What happened, or what would you love to see? Markdown works: **bold**, lists, `code`.",
					)
					.text(text),
			)
			.child(
				html::div()
					.attr("data-preview", "")
					.attr("aria-live", "polite")
					.bool_attr("hidden", true),
			)
	}
}

/// Says where to follow the item that was just filed.
fn thanks(item: &str) -> HtmlElement {
	html::p()
		.class("portal-thanks")
		.attr("role", "status")
		.child(icons::svg(
			r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m5 12.5 4.5 4.5L19 7.5"></path></svg>"#,
		))
		.text(format!("Thanks! It's filed as {item}. Follow it under "))
		.child(html::strong().text("Yours"))
		.text(".")
}

/// Points at existing requests a draft resembles, so the visitor can vote
/// instead of filing a duplicate. Nothing when there are none.
pub(super) fn similar(items: &[SimilarItem]) -> HtmlNode {
	if items.is_empty() {
		return HtmlNode::fragment([]);
	}

	let items = items.iter().map(|item| {
		html::li()
			.child(
				html::a()
					.attr("href", format!("#{}", anchor(&item.id)))
					.child(redacted(&item.title)),
			)
			.child(html::span().class("chip").text(votes(item.votes)))
	});

	html::div()
		.class("portal-similar")
		.child(html::p().text("Looks familiar — you can vote for these on the roadmap instead"))
		.child(html::ul().children(items))
		.into()
}

/// A draft as the page will show it. `rendered` is sanitized HTML.
pub(super) fn preview(rendered: &str) -> HtmlElement {
	if rendered.trim().is_empty() {
		return html::p()
			.class("editor-preview project-empty")
			.text("Nothing to preview yet.");
	}

	html::div()
		.class("editor-preview book-prose")
		.raw_html(RawHtml::trusted(rendered.to_owned()))
}

#[cfg(test)]
#[path = "__tests__/share_tests.rs"]
mod tests;
