use monochange_core::BumpSeverity;
use monochange_core::SemanticAnalysisOutcome;
use monochange_semver::semantic_change_severity;

use crate::analysis::tests::diff_public_symbols_allow_empty;

fn assert_delta(before: &str, after: &str, expected: BumpSeverity) {
	let changes = diff_public_symbols_allow_empty(before, after);
	let [change] = changes.as_slice() else {
		panic!("expected one change for {before} -> {after}, got {changes:?}");
	};
	assert_eq!(semantic_change_severity(change), expected, "{change:?}");
	if expected != BumpSeverity::Major {
		let outcome = if expected == BumpSeverity::Minor {
			SemanticAnalysisOutcome::Additive
		} else {
			SemanticAnalysisOutcome::Compatible
		};
		assert_eq!(change.assessment.as_ref().map(|a| a.outcome), Some(outcome));
	}
}

#[test]
fn schema_derive_additions() {
	for (before, after) in [
		(
			r#"#[derive(Debug)] #[serde(rename_all = "snake_case")] pub struct CommandSnapshot;"#,
			r#"#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))] #[derive(Debug)] #[serde(rename_all = "snake_case")] pub struct CommandSnapshot;"#,
		),
		(
			"#[derive(Clone, Copy)] pub enum Layout { Fixed }",
			"#[derive(Clone, Copy, schemars::JsonSchema)] pub enum Layout { Fixed }",
		),
		(
			"pub struct Data;",
			"#[derive(schemars::JsonSchema)] pub struct Data;",
		),
	] {
		assert_delta(before, after, BumpSeverity::Minor);
		assert_delta(after, before, BumpSeverity::Major);
	}
}

#[test]
fn pina_project_error_message_is_a_display_change() {
	let before = r#"#[derive(Debug, thiserror::Error)] pub enum ProjectError {
		#[error("Invalid `{field}` path `{path}` in pina.toml: {reason}")]
		InvalidConfigPath { field: &'static str, path: PathBuf, reason: &'static str },
	}"#;
	let after = before.replace(" in pina.toml", "");
	assert_delta(before, &after, BumpSeverity::Patch);
	let changes = diff_public_symbols_allow_empty(before, &after);
	let evidence = &changes[0].assessment.as_ref().unwrap().evidence;
	assert!(evidence.coverage.contains("display text"));
	for other in ["Error", "other::Error"] {
		assert_delta(
			&before.replace("thiserror::Error", other),
			&after.replace("thiserror::Error", other),
			BumpSeverity::Major,
		);
	}
}

#[test]
fn thiserror_messages_do_not_hide_api_or_conversion_changes() {
	let before =
		r#"#[derive(Debug, thiserror::Error)] pub enum E { #[error("old")] Io(std::io::Error) }"#;
	let edited = before.replace("old", "new");
	for after in [
		edited.replace("Io(", "Read("),
		edited.replace("Io(", "#[cfg(unix)] Io("),
		edited.replace("Io(", "Io(#[from] "),
		edited.replace("Io(", "Io(#[source] "),
		edited.replace("std::io::Error", "String"),
		edited.replace(") }", r#"), #[error("missing")] Missing }"#),
		edited.replace(r#""new""#, "transparent"),
		edited.replace(r#""new""#, r#""{}", .0"#),
		edited.replace(r#"#[error("new")]"#, ""),
	] {
		assert_delta(before, &after, BumpSeverity::Major);
	}
	// A new format placeholder can introduce a trait bound on T.
	let generic = r#"#[derive(thiserror::Error)] pub enum E<T> { #[error("old")] Value(T) }"#;
	assert_delta(generic, &generic.replace("old", "{0}"), BumpSeverity::Major);
}

#[test]
fn explicit_error_codes_preserve_old_values() {
	let header = "#[repr(u32)] #[non_exhaustive] #[derive(Clone, Copy)] pub enum PinaProgramError";
	let previous = format!("{header} {{ A = 0xFFFF_FFF1, B = 0xFFFF_FFF3 }}");
	for variants in [
		"New = 2, A = 0xFFFF_FFF1, B = 0xFFFF_FFF3,",
		"A = 0xFFFF_FFF1, B = 0xFFFF_FFF3, New = 4",
	] {
		let next = format!("{header} {{ {variants} }}");
		assert_delta(&previous, &next, BumpSeverity::Minor);
		assert_delta(&next, &previous, BumpSeverity::Major);
	}
}

#[test]
fn positional_names_and_trailing_commas() {
	assert_delta(
		"pub fn validate(_fields: &[String]) {}",
		"pub fn validate(fields: &[String]) {}",
		BumpSeverity::Patch,
	);
	assert_delta(
		"pub fn validate_versioned_file(path: &Path, _custom_fields: Option<&[String]>) {}",
		"pub fn validate_versioned_file(path: &Path, custom_fields: Option<&[String]>,) {}",
		BumpSeverity::Patch,
	);
	assert_delta(
		"pub enum Outcome<V> { AlreadyCurrent { version: V }, Migrated }",
		"pub enum Outcome<V> { AlreadyCurrent { /// Current version.\n version: V, }, Migrated }",
		BumpSeverity::Patch,
	);
}

#[test]
fn inherent_parameter_names_preserve_the_whole_impl_contract() {
	let previous = "pub struct T<P>(P); impl<P> T<P> { #[inline] pub fn f(&self, x: P, y: P) {} }";
	let renamed = previous.replace("x: P, y: P", "arg: P, y: P,");
	assert_delta(previous, &renamed, BumpSeverity::Patch);
	assert_delta(&renamed, previous, BumpSeverity::Patch);
	for changed in [
		renamed.replace("impl<P>", "impl<P: Copy>"),
		renamed.replace("impl<P>", "#[cfg(unix)] impl<P>"),
		renamed.replace("#[inline]", "#[cfg(unix)]"),
		renamed.replace("arg:", "#[cfg(unix)] arg:"),
		renamed.replace("&self", "&mut self"),
		renamed.replace("arg: P", "arg: u16"),
		renamed.replace("arg: P, y: P,", "y: P, x: P,"),
	] {
		assert_delta(previous, &changed, BumpSeverity::Major);
	}
}

#[test]
fn schema_addition_must_be_the_only_change() {
	assert_delta(
		"#[derive(Clone, Copy)] pub struct Data;",
		"#[derive(Copy, Clone, schemars::JsonSchema)] pub struct Data;",
		BumpSeverity::Major,
	);
	let previous = "#[derive(Clone)] #[serde(default)] pub struct Data { pub value: u8 }";
	for next in [
		"#[derive(schemars::JsonSchema)] #[serde(default)] pub struct Data { pub value: u8 }",
		"#[derive(Clone, JsonSchema)] #[serde(default)] pub struct Data { pub value: u8 }",
		"#[derive(Clone, other::JsonSchema)] #[serde(default)] pub struct Data { pub value: u8 }",
		"#[derive(Clone, Debug, schemars::JsonSchema)] #[serde(default)] pub struct Data { pub value: u8 }",
		"#[derive(Clone, schemars::JsonSchema)] #[serde(transparent)] pub struct Data { pub value: u8 }",
		"#[derive(Clone, schemars::JsonSchema)] #[serde(default)] pub struct Data { pub value: u16 }",
		"#[serde(default)] #[derive(Clone, schemars::JsonSchema)] pub struct Data { pub value: u8 }",
	] {
		assert_delta(previous, next, BumpSeverity::Major);
	}
	for extra in [
		"#[repr(C)]",
		"#[cfg(unix)]",
		"#[custom]",
		"#[derive(Debug)]",
	] {
		assert_delta(
			previous,
			&format!("{extra} #[derive(schemars::JsonSchema)] {previous}"),
			BumpSeverity::Major,
		);
	}
	let conditional = r#"#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]"#;
	for replacement in [
		"#[derive(schemars::JsonSchema)]",
		r#"#[cfg_attr(feature = "other", derive(schemars::JsonSchema))]"#,
		r#"#[cfg_attr(feature = "schema", derive(schemars::JsonSchema), repr(C))]"#,
	] {
		assert_delta(
			&format!("{conditional} {previous}"),
			&format!("{replacement} {previous}"),
			BumpSeverity::Major,
		);
	}
}

#[test]
fn enum_extension_requires_the_existing_contract() {
	let header = "#[repr(u32)] #[non_exhaustive] pub enum Code";
	let previous = format!("{header} {{ A = 1, B = 2 }}");
	for variants in [
		"A = 1, B = 2, C = 0x02",
		"A = 1, B = 2, A = 3",
		"A = 1, B = 2, C",
		"A = 1, B = 2, C = NEXT",
		"A = 1, B = 2, C(u8) = 3",
		"A = 1, B = 2, #[cfg(unix)] C = 3",
		"A = 1, B = 4, C = 3",
		"A = 1, Renamed = 2, C = 3",
		"B = 2, A = 1, C = 3",
		"A = 1, #[deprecated] B = 2, C = 3",
	] {
		assert_delta(
			&previous,
			&format!("{header} {{ {variants} }}"),
			BumpSeverity::Major,
		);
	}
	let extended = format!("{header} {{ A = 1, B = 2, C = 3 }}");
	for change in [
		extended.replace("u32", "u16"),
		extended.replace("Code", "Code<T>"),
		extended.replace("#[non_exhaustive]", ""),
	] {
		assert_delta(&previous, &change, BumpSeverity::Major);
	}
	let exhaustive = previous.replace("#[non_exhaustive]", "");
	assert_delta(&exhaustive, &extended, BumpSeverity::Major);
	assert_delta(
		&exhaustive,
		&extended.replace("#[non_exhaustive]", ""),
		BumpSeverity::Major,
	);
	assert_delta(
		&format!("{header} {{ A, B }}"),
		&format!("{header} {{ A, C, B }}"),
		BumpSeverity::Major,
	);
	assert_delta(
		"pub enum E { A { x: u8 } }",
		"pub enum E { A { x: u16, } }",
		BumpSeverity::Major,
	);
}

#[test]
fn positional_names_do_not_hide_signature_changes() {
	assert_delta(
		"pub fn f(x: u8, y: u8) {}",
		"pub fn f(y: u8, x: u8) {}",
		BumpSeverity::Major,
	);
	let previous = "pub fn f(x: u8, y: u32) {}";
	for next in [
		"pub fn f(y: u32, x: u8) {}",
		"pub fn f(a: u8) {}",
		"pub fn f(a: u8, y: u64) {}",
		"pub fn f(a: u8, y: u32) -> u8 { 0 }",
		"pub unsafe fn f(a: u8, y: u32) {}",
		"pub extern \"C\" fn f(a: u8, y: u32) {}",
		"pub fn f(#[cfg(unix)] a: u8, y: u32) {}",
		"#[custom] pub fn f(a: u8, y: u32) {}",
		"#[cfg(unix)] pub fn f(a: u8, y: u32) {}",
		"pub fn f(mut a: u8, y: u32) {}",
		"pub fn f(_: u8, y: u32) {}",
	] {
		assert_delta(previous, next, BumpSeverity::Major);
	}
	assert_delta(
		"pub fn f(&self, x: u8) {}",
		"pub fn f(&mut self, y: u8) {}",
		BumpSeverity::Major,
	);
}
