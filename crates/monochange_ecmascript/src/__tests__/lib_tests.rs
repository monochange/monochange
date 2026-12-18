use monochange_core::FileChangeKind;

use super::*;

const NPM_CONFIG: EcmascriptExportConfig = EcmascriptExportConfig {
	source_extensions: &["js", "jsx", "ts", "tsx", "mjs", "cjs", "mts", "cts"],
	module_roots_to_strip: &["src", "lib"],
	ignored_module_stems: &["index"],
	strip_declaration_stem_suffix: true,
	legacy_supports_declare_prefix: true,
	legacy_supports_namespace_exports: true,
};

const DENO_CONFIG: EcmascriptExportConfig = EcmascriptExportConfig {
	source_extensions: &["js", "jsx", "ts", "tsx", "mjs", "mts"],
	module_roots_to_strip: &["src"],
	ignored_module_stems: &["index", "mod"],
	strip_declaration_stem_suffix: false,
	legacy_supports_declare_prefix: false,
	legacy_supports_namespace_exports: false,
};

#[test]
fn parser_backed_symbol_collection_handles_multiline_and_namespace_exports() {
	let npm_file = PackageSnapshotFile {
		path: PathBuf::from("src/index.ts"),
		contents: concat!(
			"export {\n",
			"  greet as renamedGreet,\n",
			"  version,\n",
			"} from './shared';\n",
			"export * as toolkit from './toolkit';\n",
			"export default function () { return 'ok'; }\n",
		)
		.to_string(),
	};
	let deno_file = PackageSnapshotFile {
		path: PathBuf::from("mod.ts"),
		contents: concat!(
			"export {\n",
			"  run as renamedRun,\n",
			"  config,\n",
			"} from './shared.ts';\n",
			"export * as toolkit from './toolkit.ts';\n",
			"export default async function () { return 'ok'; }\n",
		)
		.to_string(),
	};

	let npm_symbols = collect_public_symbols(&npm_file, &NPM_CONFIG);
	let deno_symbols = collect_public_symbols(&deno_file, &DENO_CONFIG);

	assert!(
		npm_symbols
			.iter()
			.any(|symbol| symbol.item_path == "renamedGreet")
	);
	assert!(
		npm_symbols
			.iter()
			.any(|symbol| symbol.item_path == "version")
	);
	assert!(npm_symbols.iter().any(|symbol| {
		symbol.item_kind == "namespace_reexport" && symbol.item_path == "toolkit"
	}));
	assert!(
		npm_symbols.iter().any(|symbol| {
			symbol.item_kind == "default_export" && symbol.item_path == "default"
		})
	);
	assert!(
		deno_symbols
			.iter()
			.any(|symbol| symbol.item_path == "renamedRun")
	);
	assert!(
		deno_symbols
			.iter()
			.any(|symbol| symbol.item_path == "config")
	);
}

#[test]
fn parser_backed_symbol_collection_handles_type_reexports_and_ts_declarations() {
	let npm_file = PackageSnapshotFile {
		path: PathBuf::from("src/index.ts"),
		contents: concat!(
			"const hidden = true;\n",
			"import { hiddenImport } from './hidden';\n",
			"export { type Foo as Bar } from './types';\n",
			"export interface Greeting {}\n",
			"export type GreetingValue = string;\n",
			"export enum Mode { Light }\n",
			"export namespace Toolkit {}\n",
			"export import Legacy = Toolkit;\n",
			"export default {};\n",
		)
		.to_string(),
	};
	let deno_file = PackageSnapshotFile {
		path: PathBuf::from("mod.ts"),
		contents: concat!(
			"const hidden = true;\n",
			"import { hiddenImport } from './hidden.ts';\n",
			"export { type Foo as Bar } from './types.ts';\n",
			"export interface Greeting {}\n",
			"export type GreetingValue = string;\n",
			"export enum Mode { Light }\n",
			"export namespace Toolkit {}\n",
			"export import Legacy = Toolkit;\n",
			"export default {};\n",
		)
		.to_string(),
	};

	let npm_symbols = collect_public_symbols(&npm_file, &NPM_CONFIG);
	let deno_symbols = collect_public_symbols(&deno_file, &DENO_CONFIG);

	for symbols in [&npm_symbols, &deno_symbols] {
		assert!(
			symbols
				.iter()
				.any(|symbol| { symbol.item_kind == "type_reexport" && symbol.item_path == "Bar" })
		);
		assert!(symbols.iter().any(|symbol| symbol.item_path == "Greeting"));
		assert!(
			symbols
				.iter()
				.any(|symbol| symbol.item_path == "GreetingValue")
		);
		assert!(symbols.iter().any(|symbol| symbol.item_path == "Mode"));
		assert!(symbols.iter().any(|symbol| symbol.item_path == "Toolkit"));
		assert!(symbols.iter().any(|symbol| {
			symbol.item_kind == "default_export" && symbol.item_path == "default"
		}));
		assert!(!symbols.iter().any(|symbol| symbol.item_path == "hidden"));

		assert!(!symbols.iter().any(|symbol| symbol.item_path == "Legacy"));
	}
}

#[test]
fn parser_backed_symbol_collection_handles_specifier_exports_and_module_declarations() {
	let file = PackageSnapshotFile {
		path: PathBuf::from("src/index.ts"),
		contents: concat!(
			"export { alpha, beta };\n",
			"export type { Gamma };\n",
			"export declare module \"pub-api\" {}\n",
		)
		.to_string(),
	};

	let symbols = collect_public_symbols(&file, &NPM_CONFIG);

	assert!(
		symbols
			.iter()
			.any(|symbol| { symbol.item_kind == "reexport" && symbol.item_path == "alpha" })
	);
	assert!(
		symbols
			.iter()
			.any(|symbol| { symbol.item_kind == "reexport" && symbol.item_path == "beta" })
	);
	assert!(
		symbols
			.iter()
			.any(|symbol| { symbol.item_kind == "type_reexport" && symbol.item_path == "Gamma" })
	);
	assert!(
		symbols
			.iter()
			.any(|symbol| { symbol.item_kind == "namespace" && symbol.item_path == "pub-api" })
	);
}

#[test]
fn parser_backed_symbol_collection_handles_named_default_exports() {
	let default_function = PackageSnapshotFile {
		path: PathBuf::from("src/index.ts"),
		contents: "export default function namedDefault() { return 'ok'; }\n".to_string(),
	};
	let default_class = PackageSnapshotFile {
		path: PathBuf::from("src/index.ts"),
		contents: "export default class NamedGreeter {}\n".to_string(),
	};
	let anonymous_default_class = PackageSnapshotFile {
		path: PathBuf::from("mod.ts"),
		contents: "export default class {}\n".to_string(),
	};
	let default_interface = PackageSnapshotFile {
		path: PathBuf::from("mod.ts"),
		contents: "export default interface RunnerContract {}\n".to_string(),
	};

	let function_symbols = collect_public_symbols(&default_function, &NPM_CONFIG);
	let class_symbols = collect_public_symbols(&default_class, &NPM_CONFIG);
	let anonymous_class_symbols = collect_public_symbols(&anonymous_default_class, &DENO_CONFIG);
	let interface_symbols = collect_public_symbols(&default_interface, &DENO_CONFIG);

	assert!(
		function_symbols
			.iter()
			.any(|symbol| { symbol.item_kind == "function" && symbol.item_path == "namedDefault" })
	);
	assert!(
		class_symbols
			.iter()
			.any(|symbol| { symbol.item_kind == "class" && symbol.item_path == "NamedGreeter" })
	);
	assert!(
		anonymous_class_symbols.iter().any(|symbol| {
			symbol.item_kind == "default_export" && symbol.item_path == "default"
		})
	);
	assert!(
		interface_symbols.iter().any(|symbol| {
			symbol.item_kind == "interface" && symbol.item_path == "RunnerContract"
		})
	);
}

#[test]
fn snapshot_and_symbol_helpers_cover_additional_ecmascript_branches() {
	let npm_changed_files = vec![
		AnalyzedFileChange {
			path: PathBuf::from("packages/web/src/index.ts"),
			package_path: PathBuf::from("src/index.ts"),
			kind: FileChangeKind::Modified,
			before_contents: None,
			after_contents: Some(
				concat!(
					"export declare async function greet(name: string): Promise<string> { return name; }\n",
					"export default class Greeter {}\n",
					"export abstract class BaseGreeter {}\n",
					"export namespace Tools {}\n",
					"export type { Foo as Bar } from './types';\n",
				)
				.to_string(),
			),
		},
		AnalyzedFileChange {
			path: PathBuf::from("packages/web/README.md"),
			package_path: PathBuf::from("README.md"),
			kind: FileChangeKind::Modified,
			before_contents: None,
			after_contents: Some("ignored".to_string()),
		},
		AnalyzedFileChange {
			path: PathBuf::from("packages/web/src/legacy.ts"),
			package_path: PathBuf::from("src/legacy.ts"),
			kind: FileChangeKind::Modified,
			before_contents: Some("export const previous = true;".to_string()),
			after_contents: None,
		},
	];
	let deno_changed_files = vec![
		AnalyzedFileChange {
			path: PathBuf::from("mod.ts"),
			package_path: PathBuf::from("mod.ts"),
			kind: FileChangeKind::Modified,
			before_contents: Some("export const previous = true;".to_string()),
			after_contents: None,
		},
		AnalyzedFileChange {
			path: PathBuf::from("cli.mts"),
			package_path: PathBuf::from("cli.mts"),
			kind: FileChangeKind::Modified,
			before_contents: None,
			after_contents: Some(
				concat!(
					"export default async function run() {}\n",
					"export abstract class Runner {}\n",
					"export { build } from './build.ts';\n",
				)
				.to_string(),
			),
		},
	];

	let npm_symbols = snapshot_exported_symbols(None, &npm_changed_files, &NPM_CONFIG);
	let deno_symbols = snapshot_exported_symbols(None, &deno_changed_files, &DENO_CONFIG);

	for expected in [
		"greet",
		"Greeter",
		"BaseGreeter",
		"Tools",
		"Bar",
		"legacy::previous",
	] {
		assert!(
			npm_symbols
				.iter()
				.any(|((_, item_path), _)| item_path == expected)
		);
	}

	for expected in ["previous", "cli::run", "cli::Runner", "cli::build"] {
		assert!(
			deno_symbols
				.iter()
				.any(|((_, item_path), _)| item_path == expected)
		);
	}

	assert!(is_source_file(Path::new("src/index.cts"), &NPM_CONFIG));
	assert!(is_source_file(Path::new("cli.mts"), &DENO_CONFIG));
	assert!(!is_source_file(Path::new("build/index.ts"), &NPM_CONFIG));
	assert!(!is_source_file(Path::new("build/mod.ts"), &DENO_CONFIG));
	assert!(!is_source_file(Path::new("src/index"), &NPM_CONFIG));
	assert!(!is_source_file(Path::new("mod"), &DENO_CONFIG));
	assert_eq!(
		module_prefix_for_file(Path::new("lib/utils/index.d.ts"), &NPM_CONFIG),
		vec!["utils".to_string()]
	);
	assert_eq!(
		module_prefix_for_file(Path::new("mod.ts"), &DENO_CONFIG),
		Vec::<String>::new()
	);

	assert_eq!(
		module_prefix_for_file(Path::new("src/mod.ts"), &DENO_CONFIG),
		Vec::<String>::new()
	);

	assert!(parse_named_exports("const nope = true;").is_empty());
	assert_eq!(
		parse_named_exports("export type { Foo as Bar, , Baz } from './types';"),
		vec![
			("type_reexport".to_string(), "Bar".to_string()),
			("type_reexport".to_string(), "Baz".to_string()),
		]
	);
	assert!(parse_named_exports("export { Foo as Bar from './types';").is_empty());
	assert_eq!(
		parse_declaration_export("export default {};", &NPM_CONFIG),
		Some(("default_export", "default".to_string()))
	);
	assert_eq!(
		parse_declaration_export("export declare function greet() {}", &NPM_CONFIG),
		Some(("function", "greet".to_string()))
	);
	assert_eq!(
		parse_declaration_export("export namespace Toolkit {}", &NPM_CONFIG),
		Some(("namespace", "Toolkit".to_string()))
	);
	assert!(parse_declaration_export("export declare function run() {}", &DENO_CONFIG).is_none());
	assert!(parse_declaration_export("export namespace Toolkit {}", &DENO_CONFIG).is_none());

	assert_eq!(
		extract_quoted_text("from './toolkit'"),
		Some("./toolkit".to_string())
	);
}

#[test]
fn legacy_scanner_and_snapshot_helpers_cover_remaining_patch_lines() {
	let file = PackageSnapshotFile {
		path: PathBuf::from("exports.unknown"),
		contents: concat!(
			"const hidden = true;\n",
			"export * from './types';\n",
			"export { foo as bar, baz } from './shared';\n",
			"export async function load() {}\n",
			"export abstract class Base {}\n",
		)
		.to_string(),
	};

	let symbols = collect_public_symbols_with_legacy_scanner(&file, &NPM_CONFIG);
	assert!(symbols.iter().any(|symbol| {
		symbol.item_kind == "wildcard_reexport" && symbol.item_path == "exports::./types"
	}));
	assert!(
		symbols
			.iter()
			.any(|symbol| { symbol.item_kind == "reexport" && symbol.item_path == "exports::bar" })
	);
	assert!(
		symbols
			.iter()
			.any(|symbol| { symbol.item_kind == "reexport" && symbol.item_path == "exports::baz" })
	);
	assert!(
		symbols.iter().any(|symbol| {
			symbol.item_kind == "function" && symbol.item_path == "exports::load"
		})
	);
	assert!(
		symbols
			.iter()
			.any(|symbol| { symbol.item_kind == "class" && symbol.item_path == "exports::Base" })
	);

	let skipped_symbols = snapshot_exported_symbols(
		None,
		&[
			AnalyzedFileChange {
				path: PathBuf::from("src/empty.ts"),
				package_path: PathBuf::from("src/empty.ts"),
				kind: FileChangeKind::Modified,
				before_contents: None,
				after_contents: None,
			},
			AnalyzedFileChange {
				path: PathBuf::from("README.md"),
				package_path: PathBuf::from("README.md"),
				kind: FileChangeKind::Modified,
				before_contents: None,
				after_contents: Some("ignored".to_string()),
			},
		],
		&NPM_CONFIG,
	);
	assert!(skipped_symbols.is_empty());

	let unchanged_before = BTreeMap::from([(
		("function".to_string(), "same".to_string()),
		ExportedSymbol {
			item_kind: "function".to_string(),
			item_path: "same".to_string(),
			signature: "export function same() {}".to_string(),
			file_path: PathBuf::from("src/index.ts"),
		},
	)]);
	let unchanged_after = unchanged_before.clone();
	assert!(diff_public_symbols(&unchanged_before, &unchanged_after).is_empty());

	assert_eq!(
		parse_wildcard_reexport("export * from './types';"),
		Some("./types".to_string())
	);
	assert_eq!(
		parse_declaration_export("export async function load() {}", &NPM_CONFIG),
		Some(("function", "load".to_string()))
	);
	assert_eq!(
		parse_declaration_export("export abstract class Base {}", &NPM_CONFIG),
		Some(("class", "Base".to_string()))
	);
}

#[test]
fn diff_exported_symbols_between_snapshots_matches_full_diff_and_skips_unchanged_modules() {
	let mut before_files = vec![
		PackageSnapshotFile {
			path: PathBuf::from("src/index.ts"),
			contents: "export function greet(name: string): string { return name; }\n".to_string(),
		},
		PackageSnapshotFile {
			path: PathBuf::from("lib/index.ts"),
			contents: "export function fallback(): number { return 1; }\n".to_string(),
		},
		PackageSnapshotFile {
			path: PathBuf::from("src/internal.ts"),
			contents: "const secret = 42;\nfunction helper() { return secret; }\n".to_string(),
		},
		PackageSnapshotFile {
			path: PathBuf::from("src/removed.ts"),
			contents: "export const legacy = true;\n".to_string(),
		},
		PackageSnapshotFile {
			path: PathBuf::from("README.md"),
			contents: "# docs\n".to_string(),
		},
	];
	for index in 0..40 {
		before_files.push(PackageSnapshotFile {
			path: PathBuf::from(format!("src/mod_{index}.ts")),
			contents: format!(
				"export function fn{index}(value: number): number {{ return value; }}\n"
			),
		});
	}

	let mut after_files = before_files
		.iter()
		.filter(|file| file.path != Path::new("src/removed.ts"))
		.cloned()
		.collect::<Vec<_>>();
	for file in &mut after_files {
		if file.path == Path::new("src/index.ts") {
			file.contents =
				"export function greet(name: string, loud?: boolean): string { return name; }\n"
					.to_string();
		}
	}
	after_files.push(PackageSnapshotFile {
		path: PathBuf::from("src/added.ts"),
		contents: "export const added = 1;\n".to_string(),
	});

	let before = PackageSnapshot {
		label: "before".to_string(),
		files: before_files,
	};
	let after = PackageSnapshot {
		label: "after".to_string(),
		files: after_files,
	};

	let incremental =
		diff_exported_symbols_between_snapshots(Some(&before), Some(&after), &[], &NPM_CONFIG);
	let expected_before = snapshot_exported_symbols(Some(&before), &[], &NPM_CONFIG);
	let expected_after = snapshot_exported_symbols(Some(&after), &[], &NPM_CONFIG);
	let expected = diff_public_symbols(&expected_before, &expected_after);
	assert_eq!(incremental, expected);
	assert_eq!(incremental.len(), 3);

	// Identical snapshots skip parsing entirely and return no changes.
	assert!(
		diff_exported_symbols_between_snapshots(Some(&before), Some(&before), &[], &NPM_CONFIG)
			.is_empty()
	);

	// Missing before/after snapshot falls back cleanly to changed_files.
	let added_only = diff_exported_symbols_between_snapshots(None, Some(&after), &[], &NPM_CONFIG);
	assert!(!added_only.is_empty());

	// Files without any `export` keyword return empty without invoking the parser.
	let internal_only = PackageSnapshotFile {
		path: PathBuf::from("src/no_exports.ts"),
		contents: "const x = 1; console.log(x);\n".to_string(),
	};
	assert!(collect_public_symbols(&internal_only, &NPM_CONFIG).is_empty());
}

fn signature_changes(before: &str, after: &str, target: Option<&str>) -> Vec<SemanticChange> {
	let snapshot = |source: &str| {
		PackageSnapshot {
			label: String::new(),
			files: vec![PackageSnapshotFile {
				path: "src/hosted.ts".into(),
				contents: source.into(),
			}],
		}
	};
	let before = snapshot(before);
	let mut after = snapshot(after);
	if let Some(contents) = target {
		after.files.push(PackageSnapshotFile {
			path: "src/hosted-auth.ts".into(),
			contents: contents.into(),
		});
	}
	diff_exported_symbols_between_snapshots(Some(&before), Some(&after), &[], &NPM_CONFIG)
}

#[test]
fn typed_class_ignores_implementation_edits_and_reports_added_field() {
	let before = r"export class FeedbackClient {
		readonly base: string;
		private token?: Token;
		constructor(private readonly options: Options) { this.base = options.url; }
		private async request<T>(path: string): Promise<T> { throw path; }
		vote(id: string, on = true): Promise<{ votes: number }> {
			return this.request(id);
		}
	}";
	let after = r"export class FeedbackClient {
		/** Public endpoint */
		readonly origin: string;
		readonly base: string;
		private legacy = false;
		private requests = new Map<string, string>();
		constructor(private readonly options: Options) { this.origin = this.base = options.url; }
		private async request<T>(call: Call): Promise<T> { throw call; }
		vote(id: string, on = true): Promise<{ votes: number }> {
			return this.request({ args: { id, on } });
		}
	}";
	let changes = signature_changes(before, after, None);
	assert_eq!(changes.len(), 1);
	let change = changes.first().expect("added field");
	assert_eq!(change.kind, SemanticChangeKind::Added);
	assert_eq!(change.item_path, "hosted::FeedbackClient::origin");
	assert!(
		signature_changes(before, &after.replace("readonly origin: string;", ""), None).is_empty()
	);
}

#[test]
fn class_changes_preserve_public_contracts_and_inference() {
	let method = "get(): string { return ''; }";
	for (old, new) in [
		("readonly base: string;", ""),
		("readonly base: string;", "readonly base: number;"),
		("base: string;", "private base: string;"),
		(method, ""),
		(method, "protected get(): string { return ''; }"),
		(method, "private get(): string { return ''; }"),
		(method, "get(id: string): string { return id; }"),
		(method, "get(): number { return 1; }"),
		(
			"get(): { a: string } { return { a: '' }; }",
			"get(): { b: string } { return { b: '' }; }",
		),
		("constructor(x: number) {}", "constructor(x: string) {}"),
		(
			"constructor(public x: number) {}",
			"constructor(private x: number) {}",
		),
		(
			"private x = 1; get(v = this.x): void {}",
			"private x = ''; get(v = this.x): void {}",
		),
		("constructor() {}", "private constructor() {}"),
		("get() { return 1; }", "get() { return ''; }"),
		("value = 1;", "value = '';"),
		(
			"private x = 1; get() { return this.x; }",
			"private x = ''; get() { return this.x; }",
		),
		(
			"private x = 1\nvalue: number;",
			"private x = 1\nvalue: string;",
		),
	] {
		let class = |member: &str| format!("export class C {{ {member} }}");
		let changes = signature_changes(&class(old), &class(new), None);
		assert!(
			changes.iter().any(|change| {
				matches!(
					change.kind,
					SemanticChangeKind::Removed | SemanticChangeKind::Modified
				)
			}),
			"{old} -> {new}"
		);
	}
}

const SIGN_IN: &str =
	"export function signIn(win: Window, fetcher = win.fetch.bind(win)) { win.open(); }";
const FORWARD: &str = "import { links, signIn } from './hosted-auth.ts'; export { signIn };";

#[test]
fn named_forwarding_preserves_resolved_function_contract() {
	let typed = "export function signIn(): string { return ''; }";
	for (original, forwarding, target) in [
		(
			SIGN_IN,
			FORWARD,
			SIGN_IN.replace("win.open();", "if (!win) return; win.close();"),
		),
		(
			typed,
			"export { signIn } from './hosted-auth.ts';",
			typed.replace("''", "'ok'"),
		),
	] {
		let changes = signature_changes(original, forwarding, Some(&target));
		assert_eq!(changes.len(), 1, "{changes:?}");
		assert_eq!(
			changes.first().expect("new module").item_path,
			"hosted-auth::signIn"
		);
	}
}

fn assert_sign_in_removed(old: &str, forwarding: &str, target: Option<&str>) {
	let changes = signature_changes(old, forwarding, target);
	assert!(
		changes.iter().any(|change| {
			change.item_path == "hosted::signIn" && change.kind == SemanticChangeKind::Removed
		}),
		"{forwarding} {target:?}"
	);
}

#[test]
fn forwarding_requires_an_exact_value_binding_and_sibling_target() {
	assert_sign_in_removed(SIGN_IN, FORWARD, None);
	for forwarding in [
		"export { signIn };",
		"export { signIn } from './missing.ts';",
		"export type { signIn } from './hosted-auth.ts';",
		"import type { signIn } from './hosted-auth.ts'; export { signIn };",
		"import { other as signIn } from './hosted-auth.ts'; export { signIn };",
	] {
		assert_sign_in_removed(SIGN_IN, forwarding, Some(SIGN_IN));
	}
	for target in [
		"export { signIn } from './other.ts';",
		&format!("export namespace Other {{ {SIGN_IN} }}"),
		&SIGN_IN.replace("export function", "export default function"),
	] {
		assert_sign_in_removed(SIGN_IN, FORWARD, Some(target));
	}
}

#[test]
fn forwarding_does_not_hide_changed_parameters_or_return_types() {
	for target in [
		SIGN_IN.replace("Window", "string"),
		SIGN_IN.replace("win.fetch.bind(win)", "fetch"),
		SIGN_IN.replace("win.open();", "return 1;"),
	] {
		assert_sign_in_removed(SIGN_IN, FORWARD, Some(&target));
	}
	for (old, target) in [
		(
			"export function signIn() { return 1; }",
			"export function signIn() { return 'x'; }",
		),
		(
			"export function signIn(): string { return ''; }",
			"export function signIn(): number { return 1; }",
		),
	] {
		assert_sign_in_removed(old, FORWARD, Some(target));
	}
}
