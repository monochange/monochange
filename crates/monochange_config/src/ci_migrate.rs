//! In-place migration for legacy `[ci]` keys in `monochange.toml`.
//!
//! Uses `toml_edit` so surrounding tables, key ordering, and comments are
//! preserved while legacy `[ci]` keys are rewritten to the current schema.

use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use toml_edit::Decor;
use toml_edit::DocumentMut;
use toml_edit::Item;
use toml_edit::Key;
use toml_edit::Table;
use toml_edit::Value;

use crate::ci::parse_ci_settings_from_str;

/// Result of migrating `[ci]` configuration text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiConfigMigration {
	/// Whether any legacy `[ci]` keys were rewritten.
	pub changed: bool,
	/// Original `monochange.toml` contents.
	pub original: String,
	/// Migrated `monochange.toml` contents (identical to `original` when `changed == false`).
	pub migrated: String,
	/// Human-readable descriptions of each migrated key.
	pub changes: Vec<String>,
}

/// Rewrite legacy `[ci]` keys in `source` to the current `[ci]` schema.
///
/// Validates `source` first so syntax errors and legacy/new key conflicts fail
/// loudly instead of silently overwriting configuration.
pub fn migrate_ci_configuration(source: &str) -> MonochangeResult<CiConfigMigration> {
	// Reject invalid TOML and old+new key conflicts up front.
	let _ = parse_ci_settings_from_str(source)?;

	let mut document = source.parse::<DocumentMut>().map_err(|error| {
		MonochangeError::Config(format!("failed to parse monochange.toml: {error}"))
	})?;

	let Some(ci_table) = document.get_mut("ci").and_then(Item::as_table_mut) else {
		return Ok(CiConfigMigration {
			changed: false,
			original: source.to_string(),
			migrated: source.to_string(),
			changes: Vec::new(),
		});
	};

	let mut changes = Vec::new();
	let mut added_subtable = false;

	added_subtable |= migrate_provider_and_model(ci_table, &mut changes);
	migrate_ai_can_skip(ci_table, &mut changes);
	added_subtable |= migrate_run_everything(ci_table, &mut changes);
	added_subtable |= migrate_ignore_paths(ci_table, &mut changes);

	if changes.is_empty() {
		return Ok(CiConfigMigration {
			changed: false,
			original: source.to_string(),
			migrated: source.to_string(),
			changes,
		});
	}

	if added_subtable {
		move_jobs_after_ci_subtables(ci_table);
	}

	hide_empty_commentless_ci_header(ci_table);

	let migrated = document.to_string();

	// Sanity-check that the migrated output is valid and deprecation-free.
	let resolved = parse_ci_settings_from_str(&migrated)?;
	debug_assert!(
		resolved.deprecation_warnings.is_empty(),
		"migrated [ci] config still had deprecation warnings: {:?}",
		resolved.deprecation_warnings
	);

	Ok(CiConfigMigration {
		changed: true,
		original: source.to_string(),
		migrated,
		changes,
	})
}

/// Migrate `[ci].provider` (and optional string `[ci].model`) into `model = "off"` or `[ci.model]`.
fn migrate_provider_and_model(ci_table: &mut Table, changes: &mut Vec<String>) -> bool {
	let Some((provider_key, provider_item)) = ci_table.remove_entry("provider") else {
		return false;
	};
	let Some(provider_name) = provider_item.as_str().map(ToString::to_string) else {
		// Unreachable after `parse_ci_settings_from_str`, but keep the entry intact if so.
		ci_table.insert_formatted(&provider_key, provider_item);
		return false;
	};

	let legacy_model = remove_legacy_model_string(ci_table);

	if provider_name == "graph" {
		let new_item = string_item_with_decor("off", value_decor(&provider_item));
		let new_key = renamed_key("model", &provider_key);
		ci_table.insert_formatted(&new_key, new_item);
		changes.push(r#"`provider = "graph"` -> `model = "off"`"#.to_string());

		if legacy_model.is_some() {
			changes
				.push(r#"removed unused legacy string `model` with `model = "off"`"#.to_string());
		}

		return false;
	}

	let created = ensure_subtable(ci_table, "model");
	let model_table = ci_table
		.get_mut("model")
		.and_then(Item::as_table_mut)
		.unwrap_or_else(|| unreachable!("`ensure_subtable` guarantees `[ci.model]` exists"));

	model_table.insert_formatted(&renamed_key("provider", &provider_key), provider_item);
	changes.push(format!(
		"`provider = \"{provider_name}\"` -> `[ci.model].provider`"
	));

	if let Some((model_key, model_item)) = legacy_model {
		model_table.insert_formatted(&renamed_key("name", &model_key), model_item);
		changes.push("`model` -> `[ci.model].name`".to_string());
	}

	created
}

/// Remove a legacy bare string `model` key when it is not `"off"` or `"account"`.
fn remove_legacy_model_string(ci_table: &mut Table) -> Option<(Key, Item)> {
	let is_legacy_string = ci_table
		.get("model")
		.and_then(Item::as_str)
		.is_some_and(|value| value != "off" && value != "account");

	if is_legacy_string {
		ci_table.remove_entry("model")
	} else {
		None
	}
}

/// Migrate `[ci].ai_can_skip` into `[ci].rigor`.
fn migrate_ai_can_skip(ci_table: &mut Table, changes: &mut Vec<String>) {
	let Some((old_key, old_item)) = ci_table.remove_entry("ai_can_skip") else {
		return;
	};
	let Some(can_skip) = old_item.as_bool() else {
		ci_table.insert_formatted(&old_key, old_item);
		return;
	};

	let rigor = if can_skip { "balanced" } else { "strict" };
	let new_item = string_item_with_decor(rigor, value_decor(&old_item));
	let new_key = renamed_key("rigor", &old_key);

	ci_table.insert_formatted(&new_key, new_item);
	changes.push(format!(
		"`ai_can_skip = {can_skip}` -> `rigor = \"{rigor}\"`"
	));
}

/// Migrate legacy `unconditional_*` and `max_skips_on_main` keys into `[ci.run_everything]`.
fn migrate_run_everything(ci_table: &mut Table, changes: &mut Vec<String>) -> bool {
	const MAPPINGS: &[(&str, &str)] = &[
		("unconditional_events", "events"),
		("unconditional_branches", "branches"),
		("unconditional_paths", "paths"),
		("max_skips_on_main", "after_skips_on_main"),
	];

	let mut moved = Vec::new();

	for &(old_name, new_name) in MAPPINGS {
		if let Some((old_key, old_item)) = ci_table.remove_entry(old_name) {
			moved.push((old_name, new_name, old_key, old_item));
		}
	}

	if moved.is_empty() {
		return false;
	}

	let created = ensure_subtable(ci_table, "run_everything");
	let table = ci_table
		.get_mut("run_everything")
		.and_then(Item::as_table_mut)
		.unwrap_or_else(|| {
			unreachable!("`ensure_subtable` guarantees `[ci.run_everything]` exists")
		});

	for (old_name, new_name, old_key, old_item) in moved {
		table.insert_formatted(&renamed_key(new_name, &old_key), old_item);
		changes.push(format!("`{old_name}` -> `[ci.run_everything].{new_name}`"));
	}

	created
}

/// Migrate legacy `[ci].ignore_paths` into `[ci.ignore].paths`.
fn migrate_ignore_paths(ci_table: &mut Table, changes: &mut Vec<String>) -> bool {
	let Some((old_key, old_item)) = ci_table.remove_entry("ignore_paths") else {
		return false;
	};

	let created = ensure_subtable(ci_table, "ignore");
	let table = ci_table
		.get_mut("ignore")
		.and_then(Item::as_table_mut)
		.unwrap_or_else(|| unreachable!("`ensure_subtable` guarantees `[ci.ignore]` exists"));

	table.insert_formatted(&renamed_key("paths", &old_key), old_item);
	changes.push("`ignore_paths` -> `[ci.ignore].paths`".to_string());

	created
}

/// Ensure a direct child subtable exists under `ci_table`, returning `true` if newly created.
fn ensure_subtable(ci_table: &mut Table, name: &str) -> bool {
	if ci_table.get(name).is_some_and(Item::is_table) {
		return false;
	}

	let mut table = Table::new();
	table.decor_mut().set_prefix("\n");
	ci_table.insert(name, Item::Table(table));

	true
}

/// Keep `[ci.jobs.*]` after newly created `[ci.model]`, `[ci.run_everything]`, and `[ci.ignore]` tables.
fn move_jobs_after_ci_subtables(ci_table: &mut Table) {
	if let Some((jobs_key, jobs_item)) = ci_table.remove_entry("jobs") {
		ci_table.insert_formatted(&jobs_key, jobs_item);
	}

	// Clear explicit source positions on `[ci]` children so newly inserted
	// subtables and `[ci.jobs]` render in their logical table order.
	for (_, item) in ci_table.iter_mut() {
		clear_positions(item);
	}
}

/// Clear `toml_edit` source positions recursively on a table item.
fn clear_positions(item: &mut Item) {
	if let Some(table) = item.as_table_mut() {
		table.set_position(None);

		for (_, child) in table.iter_mut() {
			clear_positions(child);
		}
	}
}

/// Hide an empty `[ci]` table header when it has no direct scalar keys and no header comments.
fn hide_empty_commentless_ci_header(ci_table: &mut Table) {
	let has_direct_values = ci_table.iter().any(|(_, item)| item.is_value());

	if has_direct_values {
		return;
	}

	let has_header_comment = ci_table
		.decor()
		.prefix()
		.and_then(|raw| raw.as_str())
		.is_some_and(|prefix| prefix.contains('#'))
		|| ci_table
			.decor()
			.suffix()
			.and_then(|raw| raw.as_str())
			.is_some_and(|suffix| suffix.contains('#'));

	if !has_header_comment {
		ci_table.set_implicit(true);
	}
}

/// Create a `Key` with `new_name` preserving the leading/trailing decor of `old_key`.
fn renamed_key(new_name: &str, old_key: &Key) -> Key {
	let mut key = Key::new(new_name);
	*key.leaf_decor_mut() = old_key.leaf_decor().clone();
	key
}

/// Extract the `Decor` of a TOML value item, if present.
fn value_decor(item: &Item) -> Option<Decor> {
	item.as_value().map(|value| value.decor().clone())
}

/// Build a TOML string value item while preserving `decor` (including inline comments).
fn string_item_with_decor(value: &str, decor: Option<Decor>) -> Item {
	let mut toml_value = Value::from(value);

	if let Some(decor) = decor {
		*toml_value.decor_mut() = decor;
	}

	Item::Value(toml_value)
}
