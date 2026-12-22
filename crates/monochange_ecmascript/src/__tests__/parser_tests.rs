use std::path::Path;

use super::*;

#[test]
fn parses_destructuring_variables_multiline_types_and_const_enums() {
	let source = concat!(
		"// export function commentedOut() {}\n",
		"/* export const blockCommented = 1; */\n",
		"const text = \"export const inString = 1;\";\n",
		"const tmpl = `hello ${(() => { const x = 'export const inTemplate = 1;'; return x; })()}`;\n",
		"const rx = /export const inRegex = 1;[/]/gi;\n",
		"const obj = { export: true };\n",
		"const prop = obj.export;\n",
		"export const { a, b: renamedB = 1, ...restObj } = sourceObj, [first, , third = 3, ...restArr] = sourceArr;\n",
		"export let mutableValue: number = 1, secondMutable = 2;\n",
		"export var legacyVar = true;\n",
		"export const enum Flags { A = 1, B = 2 }\n",
		"export type UnionType =\n",
		"  | { kind: 'a' }\n",
		"  | { kind: 'b' };\n",
		"export function withObjectReturn<T extends Record<string, unknown>>(x: T): { ok: boolean } {\n",
		"  return { ok: true };\n",
		"}\n",
		"export declare function ambientObjectReturn(): { ok: boolean };\n",
		"export function* generatorFn() { yield 1; }\n",
		"export * from './all' with { type: 'json' };\n",
		"export * as \"quoted-ns\" from './ns';\n",
		"export { type as typeAlias, type Foo as \"bar-name\" } from './types' assert { type: 'json' };\n",
		"export default class extends Base {}\n",
		"export declare global { interface Window { ok: boolean; } }\n",
		"export = commonJsExport;\n",
	);

	let symbols = parse_exported_symbols(source, &[], Path::new("src/index.ts"));
	let pairs: Vec<(&str, &str)> = symbols
		.iter()
		.map(|s| (s.item_kind.as_str(), s.item_path.as_str()))
		.collect();

	for expected in [
		("constant", "a"),
		("constant", "renamedB"),
		("constant", "restObj"),
		("constant", "first"),
		("constant", "third"),
		("constant", "restArr"),
		("variable", "mutableValue"),
		("variable", "secondMutable"),
		("variable", "legacyVar"),
		("enum", "Flags"),
		("type_alias", "UnionType"),
		("function", "withObjectReturn"),
		("function", "ambientObjectReturn"),
		("function", "generatorFn"),
		("wildcard_reexport", "./all"),
		("namespace_reexport", "quoted-ns"),
		("reexport", "typeAlias"),
		("type_reexport", "bar-name"),
		("default_export", "default"),
	] {
		assert!(
			pairs.contains(&expected),
			"missing expected symbol {expected:?} in {pairs:?}"
		);
	}

	for forbidden in [
		"commentedOut",
		"blockCommented",
		"inString",
		"inTemplate",
		"inRegex",
		"Window",
		"commonJsExport",
		"extends",
	] {
		assert!(
			!symbols.iter().any(|s| s.item_path == forbidden),
			"unexpected symbol {forbidden} in {pairs:?}"
		);
	}

	let obj_fn = symbols
		.iter()
		.find(|s| s.item_path == "withObjectReturn")
		.unwrap_or_else(|| panic!("missing withObjectReturn"));
	assert_eq!(
		obj_fn.signature,
		"export function withObjectReturn<T extends Record<string, unknown>>(x: T): { ok: boolean };"
	);

	let ambient_fn = symbols
		.iter()
		.find(|s| s.item_path == "ambientObjectReturn")
		.unwrap_or_else(|| panic!("missing ambientObjectReturn"));
	assert_eq!(
		ambient_fn.signature,
		"export declare function ambientObjectReturn(): { ok: boolean };"
	);
}

#[test]
fn handles_asi_newlines_jsx_and_unicode_identifiers() {
	let source = concat!(
		"export const alpha = 1\n",
		"export const café = () => <div>hello</div>\n",
		"const ratio = 10 / 2 / 5\n",
		"export const result = alpha\n",
		"  as number\n",
		"export default async function () {\n",
		"  return /foo\\/bar/i.test('foo/bar');\n",
		"}\n",
		"export interface Greeter extends Base {\n",
		"  greet(): string;\n",
		"}\n",
		"export declare module 'ambient-mod';\n",
	);

	let symbols = parse_exported_symbols(source, &["ui".to_string()], Path::new("src/ui.tsx"));
	assert!(
		symbols
			.iter()
			.any(|s| s.item_kind == "constant" && s.item_path == "ui::alpha")
	);
	assert!(
		symbols
			.iter()
			.any(|s| s.item_kind == "constant" && s.item_path == "ui::café")
	);
	assert!(
		symbols
			.iter()
			.any(|s| s.item_kind == "constant" && s.item_path == "ui::result")
	);
	assert!(
		symbols
			.iter()
			.any(|s| s.item_kind == "default_export" && s.item_path == "ui::default")
	);
	assert!(
		symbols
			.iter()
			.any(|s| s.item_kind == "interface" && s.item_path == "ui::Greeter")
	);
	assert!(
		symbols
			.iter()
			.any(|s| s.item_kind == "namespace" && s.item_path == "ui::ambient-mod")
	);
	assert!(is_supported_ecmascript_path(Path::new("src/ui.tsx")));
	assert!(!is_supported_ecmascript_path(Path::new("src/ui.unknown")));
}

fn typescript_symbols(source: &str) -> Vec<(String, String, String)> {
	parse_exported_symbols(source, &[], Path::new("src/index.ts"))
		.into_iter()
		.map(|symbol| (symbol.item_kind, symbol.item_path, symbol.signature))
		.collect()
}

#[test]
fn class_without_constructor_has_the_same_signature_with_or_without_members() {
	let class = |signature: &str| ("class".into(), "Runner".into(), signature.into());
	let field = (
		"class_field".into(),
		"Runner::id".into(),
		"id: string;".into(),
	);
	let method = (
		"class_method".into(),
		"Runner::run".into(),
		"run(): void".into(),
	);
	let empty = class("export class Runner {}");

	for source in [
		"export class Runner {}",
		"export class Runner { }",
		"export class Runner {\n}",
		"export class Runner {\n\tprivate cache = 1;\n}",
	] {
		assert_eq!(
			typescript_symbols(source),
			std::slice::from_ref(&empty),
			"{source}"
		);
	}
	assert_eq!(
		typescript_symbols("export class Runner {\n\tid: string;\n\trun(): void {}\n}"),
		[field, method, empty]
	);
}

#[test]
fn class_signature_keeps_an_explicit_constructor() {
	for (source, expected) in [
		(
			"export class Runner { constructor() {} }",
			"export class Runner { constructor() }",
		),
		(
			"export class Runner {\n\tprivate constructor(id: string) {}\n}",
			"export class Runner { private constructor(id: string) }",
		),
	] {
		assert_eq!(
			typescript_symbols(source),
			[("class".into(), "Runner".into(), expected.into())],
			"{source}"
		);
	}
}
