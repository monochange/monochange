use std::collections::BTreeMap;
use std::path::Path;

use crate::ExportedSymbol;
use crate::function_signature_without_body;
use crate::normalize_signature;
use crate::push_symbol;

const SUPPORTED_EXTENSIONS: &[&str] = &["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"];

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum TokenKind {
	Ident,
	String,
	Template,
	Regex,
	Arrow,
	Spread,
	Punct(char),
	Other,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
struct Token {
	kind: TokenKind,
	start: usize,
	end: usize,
	newline_before: bool,
}

impl Token {
	fn text(self, source: &str) -> &str {
		source.get(self.start..self.end).unwrap_or_default()
	}

	fn is_ident(self, source: &str, expected: &str) -> bool {
		self.kind == TokenKind::Ident && self.text(source) == expected
	}
}

pub(crate) fn is_supported_ecmascript_path(path: &Path) -> bool {
	path.extension()
		.and_then(|ext| ext.to_str())
		.is_some_and(|ext| {
			SUPPORTED_EXTENSIONS
				.iter()
				.any(|supported| supported.eq_ignore_ascii_case(ext))
		})
}

pub(crate) fn parse_exported_symbols(
	source: &str,
	module_prefix: &[String],
	file_path: &Path,
) -> Vec<ExportedSymbol> {
	let tokens = tokenize(source);
	let mut symbols = Vec::new();
	let mut index = 0usize;
	let mut brace_depth = 0usize;
	let mut paren_depth = 0usize;
	let mut bracket_depth = 0usize;

	while let Some(&token) = tokens.get(index) {
		if brace_depth == 0
			&& paren_depth == 0
			&& bracket_depth == 0
			&& token.is_ident(source, "export")
			&& !is_member_or_property_position(&tokens, index)
		{
			index = parse_export_statement(
				source,
				&tokens,
				index,
				module_prefix,
				file_path,
				&mut symbols,
			);
			continue;
		}

		match token.kind {
			TokenKind::Punct('{') => brace_depth += 1,
			TokenKind::Punct('}') => brace_depth = brace_depth.saturating_sub(1),
			TokenKind::Punct('(') => paren_depth += 1,
			TokenKind::Punct(')') => paren_depth = paren_depth.saturating_sub(1),
			TokenKind::Punct('[') => bracket_depth += 1,
			TokenKind::Punct(']') => bracket_depth = bracket_depth.saturating_sub(1),
			_ => {}
		}

		index += 1;
	}

	symbols
}

// Restrict forwarding to a single value binding and an explicit sibling path.
// Never guess a module by basename, follow another re-export, or resolve aliases.
pub(super) fn forwarded_module<'a>(source: &'a str, name: &str) -> Option<&'a str> {
	let tokens = tokenize(source);
	let mut imported = None;
	let mut exported = false;
	for statement in module_statements(source, &tokens) {
		let [keyword, open, ..] = statement else {
			continue;
		};
		if open.kind != TokenKind::Punct('{') {
			continue;
		}
		let end = skip_balanced(statement, 1, '{', '}');
		let bindings = statement.get(2..end.checked_sub(1)?)?;
		if !bindings
			.split(|t| t.kind == TokenKind::Punct(','))
			.any(|entry| matches!(entry, [binding] if binding.is_ident(source, name)))
		{
			continue;
		}
		if keyword.is_ident(source, "export") {
			if exported {
				return None;
			}
			exported = true;
		}
		if statement
			.get(end)
			.is_some_and(|t| t.is_ident(source, "from"))
		{
			let path = statement.get(end + 1)?;
			if path.kind != TokenKind::String || imported.is_some() {
				return None;
			}
			let raw = path.text(source);
			imported = Some(raw.get(1..raw.len().checked_sub(1)?)?.strip_prefix("./")?);
		}
	}
	let sibling = imported?;
	(exported
		&& !sibling.contains(['/', '\\'])
		&& Path::new(sibling)
			.extension()
			.is_some_and(|ext| ext == "ts"))
	.then_some(sibling)
}

// Do not equate inferred value returns using the body-free function signature.
// Even a nested value return makes this check inconclusive.
pub(super) fn direct_function_header<'a>(source: &'a str, name: &str) -> Option<&'a str> {
	let tokens = tokenize(source);
	let mut header = None;
	for statement in module_statements(source, &tokens) {
		let [export, function, identifier, open, ..] = statement else {
			continue;
		};
		if !export.is_ident(source, "export")
			|| !function.is_ident(source, "function")
			|| !identifier.is_ident(source, name)
		{
			continue;
		}
		if header.is_some() || open.kind != TokenKind::Punct('(') {
			return None;
		}
		let (cursor, typed) = function_body_start(statement, 3)?;
		let block = statement.get(cursor)?;
		let end = skip_balanced(statement, cursor, '{', '}');
		let body = statement.get(cursor..end)?;
		if body.last()?.kind != TokenKind::Punct('}') {
			return None;
		}
		if !typed
			&& body.iter().zip(body.iter().skip(1)).any(|(ret, next)| {
				ret.is_ident(source, "return") && next.kind != TokenKind::Punct(';')
			}) {
			return None;
		}
		header = Some(source.get(export.start..block.start)?.trim_end());
	}
	header
}

fn module_statements<'a>(
	source: &'a str,
	tokens: &'a [Token],
) -> impl Iterator<Item = &'a [Token]> {
	let mut cursor = 0;
	std::iter::from_fn(move || {
		while let Some(token) = tokens.get(cursor) {
			let start = cursor;
			cursor = match token.kind {
				TokenKind::Punct('{') => skip_balanced(tokens, cursor, '{', '}'),
				TokenKind::Punct('(') => skip_balanced(tokens, cursor, '(', ')'),
				TokenKind::Punct('[') => skip_balanced(tokens, cursor, '[', ']'),
				_ => cursor + 1,
			};
			if matches!(token.text(source), "import" | "export")
				&& !is_member_or_property_position(tokens, start)
			{
				return tokens.get(start..);
			}
		}
		None
	})
}

fn is_member_or_property_position(tokens: &[Token], index: usize) -> bool {
	let Some(previous_index) = index.checked_sub(1) else {
		return false;
	};
	let Some(previous) = tokens.get(previous_index) else {
		return false;
	};
	matches!(
		previous.kind,
		TokenKind::Punct('.' | ':' | '?') | TokenKind::Spread
	)
}

fn parse_export_statement(
	source: &str,
	tokens: &[Token],
	export_index: usize,
	module_prefix: &[String],
	file_path: &Path,
	output: &mut Vec<ExportedSymbol>,
) -> usize {
	let Some(export_token) = tokens.get(export_index) else {
		return export_index + 1;
	};
	let export_start = export_token.start;
	let next_index = export_index + 1;
	let Some(next_token) = tokens.get(next_index) else {
		return next_index;
	};

	// `export * [as ns] from '...'`
	if next_token.kind == TokenKind::Punct('*') {
		return parse_export_all(
			source,
			tokens,
			export_start,
			next_index,
			module_prefix,
			file_path,
			output,
		);
	}

	// `export { ... } [from '...']` or `export type { ... } [from '...']`
	if next_token.kind == TokenKind::Punct('{')
		|| (next_token.is_ident(source, "type")
			&& tokens
				.get(next_index + 1)
				.is_some_and(|tok| tok.kind == TokenKind::Punct('{')))
	{
		return parse_export_named(
			source,
			tokens,
			export_start,
			next_index,
			module_prefix,
			file_path,
			output,
		);
	}

	// `export default ...`
	if next_token.is_ident(source, "default") {
		return parse_export_default(
			source,
			tokens,
			export_start,
			next_index + 1,
			module_prefix,
			file_path,
			output,
		);
	}

	// `export [declare] ...`
	let mut cursor = next_index;
	if next_token.is_ident(source, "declare")
		&& tokens
			.get(cursor + 1)
			.is_some_and(|tok| !tok.newline_before)
	{
		cursor += 1;
	}

	let Some(decl_token) = tokens.get(cursor) else {
		return cursor;
	};

	// `export import ...` or `export [declare] global { ... }` are intentionally ignored.
	if decl_token.is_ident(source, "import") {
		return consume_statement_end(source, tokens, cursor).1;
	}
	if decl_token.is_ident(source, "global") {
		return consume_block_or_statement(source, tokens, cursor).1;
	}

	// `export [declare] [async] function [*] <name>(...) ...`
	if is_function_start(source, tokens, cursor) {
		return parse_function_export(
			source,
			tokens,
			export_start,
			cursor,
			false,
			module_prefix,
			file_path,
			output,
		);
	}

	// `export [declare] [abstract] class <name> ... { ... }`
	if is_class_start(source, tokens, cursor) {
		return parse_class_export(
			source,
			tokens,
			export_start,
			cursor,
			false,
			module_prefix,
			file_path,
			output,
		);
	}

	// `export [declare] interface <name> ... { ... }`
	if decl_token.is_ident(source, "interface") {
		return parse_named_block_export(
			source,
			tokens,
			export_start,
			cursor + 1,
			"interface",
			module_prefix,
			file_path,
			output,
		);
	}

	// `export [declare] [const] enum <name> { ... }`
	if decl_token.is_ident(source, "enum")
		|| (decl_token.is_ident(source, "const")
			&& tokens
				.get(cursor + 1)
				.is_some_and(|tok| tok.is_ident(source, "enum")))
	{
		let name_index = if decl_token.is_ident(source, "const") {
			cursor + 2
		} else {
			cursor + 1
		};
		return parse_named_block_export(
			source,
			tokens,
			export_start,
			name_index,
			"enum",
			module_prefix,
			file_path,
			output,
		);
	}

	// `export [declare] namespace|module <name-or-string> { ... }`
	if decl_token.is_ident(source, "namespace") || decl_token.is_ident(source, "module") {
		return parse_namespace_export(
			source,
			tokens,
			export_start,
			cursor + 1,
			module_prefix,
			file_path,
			output,
		);
	}

	// `export [declare] type <name> ... = ...;`
	if decl_token.is_ident(source, "type") {
		let name = tokens
			.get(cursor + 1)
			.filter(|tok| tok.kind == TokenKind::Ident)
			.map(|tok| tok.text(source).to_string());
		let (stmt_end, after_stmt) = consume_statement_end(source, tokens, cursor + 1);
		if let Some(name) = name {
			let signature =
				normalize_signature(source.get(export_start..stmt_end).unwrap_or_default());
			push_symbol(
				output,
				"type_alias",
				module_prefix,
				name,
				&signature,
				file_path,
			);
		}
		return after_stmt;
	}

	// `export [declare] const|let|var <declarators>;`
	if decl_token.is_ident(source, "const")
		|| decl_token.is_ident(source, "let")
		|| decl_token.is_ident(source, "var")
	{
		let item_kind = if decl_token.is_ident(source, "const") {
			"constant"
		} else {
			"variable"
		};
		let (stmt_end, after_stmt) = consume_statement_end(source, tokens, cursor + 1);
		let signature = normalize_signature(source.get(export_start..stmt_end).unwrap_or_default());
		let decl_tokens_end = if after_stmt > cursor + 1
			&& tokens
				.get(after_stmt - 1)
				.is_some_and(|tok| tok.kind == TokenKind::Punct(';'))
		{
			after_stmt - 1
		} else {
			after_stmt
		};
		let decl_slice = tokens.get(cursor + 1..decl_tokens_end).unwrap_or_default();
		let mut names = Vec::new();
		collect_variable_binding_names(source, decl_slice, &mut names);
		for name in names {
			push_symbol(
				output,
				item_kind,
				module_prefix,
				name,
				&signature,
				file_path,
			);
		}
		return after_stmt;
	}

	// Unrecognized export form (e.g. `export = foo;`) — skip statement cleanly.
	consume_statement_end(source, tokens, cursor).1
}

fn parse_export_all(
	source: &str,
	tokens: &[Token],
	export_start: usize,
	star_index: usize,
	module_prefix: &[String],
	file_path: &Path,
	output: &mut Vec<ExportedSymbol>,
) -> usize {
	let mut cursor = star_index + 1;
	let mut namespace_name = None;

	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.is_ident(source, "as"))
	{
		cursor += 1;
		if let Some(name_tok) = tokens.get(cursor) {
			namespace_name = token_export_name(source, *name_tok);
			cursor += 1;
		}
	}

	let mut source_module = None;
	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.is_ident(source, "from"))
	{
		cursor += 1;
		if let Some(src_tok) = tokens.get(cursor)
			&& src_tok.kind == TokenKind::String
		{
			source_module = Some(unquote_string(src_tok.text(source)));
			cursor += 1;
		}
	}

	cursor = skip_import_attributes(source, tokens, cursor);
	let (stmt_end, after_stmt) = consume_optional_semicolon(tokens, cursor, export_start);
	let signature = normalize_signature(source.get(export_start..stmt_end).unwrap_or_default());

	if let Some(exported) = namespace_name {
		push_symbol(
			output,
			"namespace_reexport",
			module_prefix,
			exported,
			&signature,
			file_path,
		);
	} else if let Some(module_name) = source_module {
		push_symbol(
			output,
			"wildcard_reexport",
			module_prefix,
			module_name,
			&signature,
			file_path,
		);
	}

	after_stmt
}

fn parse_export_named(
	source: &str,
	tokens: &[Token],
	export_start: usize,
	start_index: usize,
	module_prefix: &[String],
	file_path: &Path,
	output: &mut Vec<ExportedSymbol>,
) -> usize {
	let mut cursor = start_index;
	let outer_is_type = tokens
		.get(cursor)
		.is_some_and(|tok| tok.is_ident(source, "type"));
	if outer_is_type {
		cursor += 1;
	}

	let open_brace = cursor;
	let after_brace = skip_balanced(tokens, open_brace, '{', '}');
	let inner_end = after_brace.saturating_sub(1).max(open_brace + 1);
	let inner_tokens = tokens.get(open_brace + 1..inner_end).unwrap_or_default();

	let mut after_clause = after_brace;
	if tokens
		.get(after_clause)
		.is_some_and(|tok| tok.is_ident(source, "from"))
	{
		after_clause += 1;
		if tokens
			.get(after_clause)
			.is_some_and(|tok| tok.kind == TokenKind::String)
		{
			after_clause += 1;
		}
		after_clause = skip_import_attributes(source, tokens, after_clause);
	}

	let (stmt_end, after_stmt) = consume_optional_semicolon(tokens, after_clause, export_start);
	let signature = normalize_signature(source.get(export_start..stmt_end).unwrap_or_default());

	for specifier in inner_tokens.split(|tok| tok.kind == TokenKind::Punct(',')) {
		if specifier.is_empty() {
			continue;
		}
		let spec_is_type = specifier.len() >= 2
			&& specifier
				.first()
				.is_some_and(|tok| tok.is_ident(source, "type"))
			&& specifier
				.get(1)
				.is_some_and(|tok| !tok.is_ident(source, "as"));
		let active = if spec_is_type {
			specifier.get(1..).unwrap_or_default()
		} else {
			specifier
		};
		let exported =
			if active.len() >= 3 && active.get(1).is_some_and(|tok| tok.is_ident(source, "as")) {
				active
					.get(2)
					.and_then(|tok| token_export_name(source, *tok))
			} else {
				active
					.first()
					.and_then(|tok| token_export_name(source, *tok))
			};

		let Some(exported_name) = exported else {
			continue;
		};
		let item_kind = if outer_is_type || spec_is_type {
			"type_reexport"
		} else {
			"reexport"
		};
		push_symbol(
			output,
			item_kind,
			module_prefix,
			exported_name,
			&signature,
			file_path,
		);
	}

	after_stmt
}

fn parse_export_default(
	source: &str,
	tokens: &[Token],
	export_start: usize,
	cursor: usize,
	module_prefix: &[String],
	file_path: &Path,
	output: &mut Vec<ExportedSymbol>,
) -> usize {
	if is_function_start(source, tokens, cursor) {
		return parse_function_export(
			source,
			tokens,
			export_start,
			cursor,
			true,
			module_prefix,
			file_path,
			output,
		);
	}

	if is_class_start(source, tokens, cursor) {
		return parse_class_export(
			source,
			tokens,
			export_start,
			cursor,
			true,
			module_prefix,
			file_path,
			output,
		);
	}

	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.is_ident(source, "interface"))
	{
		return parse_named_block_export(
			source,
			tokens,
			export_start,
			cursor + 1,
			"interface",
			module_prefix,
			file_path,
			output,
		);
	}

	let (stmt_end, after_stmt) = consume_statement_end(source, tokens, cursor);
	let signature = normalize_signature(source.get(export_start..stmt_end).unwrap_or_default());
	push_symbol(
		output,
		"default_export",
		module_prefix,
		"default",
		&signature,
		file_path,
	);
	after_stmt
}

fn is_function_start(source: &str, tokens: &[Token], cursor: usize) -> bool {
	let Some(token) = tokens.get(cursor) else {
		return false;
	};
	if token.is_ident(source, "function") {
		return true;
	}
	token.is_ident(source, "async")
		&& tokens
			.get(cursor + 1)
			.is_some_and(|next| !next.newline_before && next.is_ident(source, "function"))
}

fn is_class_start(source: &str, tokens: &[Token], cursor: usize) -> bool {
	let Some(token) = tokens.get(cursor) else {
		return false;
	};
	if token.is_ident(source, "class") {
		return true;
	}
	token.is_ident(source, "abstract")
		&& tokens
			.get(cursor + 1)
			.is_some_and(|next| !next.newline_before && next.is_ident(source, "class"))
}

#[allow(clippy::too_many_arguments)]
fn parse_function_export(
	source: &str,
	tokens: &[Token],
	export_start: usize,
	start_cursor: usize,
	is_default: bool,
	module_prefix: &[String],
	file_path: &Path,
	output: &mut Vec<ExportedSymbol>,
) -> usize {
	let mut cursor = start_cursor;
	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.is_ident(source, "async"))
	{
		cursor += 1;
	}
	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.is_ident(source, "function"))
	{
		cursor += 1;
	}
	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.kind == TokenKind::Punct('*'))
	{
		cursor += 1;
	}

	let name = tokens
		.get(cursor)
		.filter(|tok| tok.kind == TokenKind::Ident)
		.map(|tok| tok.text(source).to_string());
	if name.is_some() {
		cursor += 1;
	}

	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.kind == TokenKind::Punct('<'))
	{
		cursor = skip_angle_brackets(tokens, cursor);
	}
	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.kind == TokenKind::Punct('('))
	{
		cursor = skip_balanced(tokens, cursor, '(', ')');
	}

	let has_return_type = tokens
		.get(cursor)
		.is_some_and(|tok| tok.kind == TokenKind::Punct(':'));
	let mut body_start = None;
	let mut stmt_end = tokens
		.get(cursor.saturating_sub(1))
		.map_or(export_start, |tok| tok.end);

	while let Some(&tok) = tokens.get(cursor) {
		match tok.kind {
			TokenKind::Punct(';') => {
				stmt_end = tok.end;
				cursor += 1;
				break;
			}
			TokenKind::Punct('(') => {
				cursor = skip_balanced(tokens, cursor, '(', ')');
			}
			TokenKind::Punct('[') => {
				cursor = skip_balanced(tokens, cursor, '[', ']');
			}
			TokenKind::Punct('{') => {
				let after_block = skip_balanced(tokens, cursor, '{', '}');
				let block_end = tokens
					.get(after_block.saturating_sub(1))
					.map_or(tok.end, |end_tok| end_tok.end);
				let continues_return_type = has_return_type
					&& tokens.get(after_block).is_some_and(|next| {
						matches!(
							next.kind,
							TokenKind::Punct('|' | '&' | '[' | '{' | ';' | '?')
						) || next.is_ident(source, "extends")
					});
				cursor = after_block;
				if continues_return_type {
					stmt_end = block_end;
					continue;
				}
				body_start = Some(tok.start.saturating_sub(export_start));
				stmt_end = block_end;
				break;
			}
			_ => {
				stmt_end = tok.end;
				cursor += 1;
			}
		}
	}

	let raw_signature = source.get(export_start..stmt_end).unwrap_or_default();
	let public_signature = function_signature_without_body(raw_signature, body_start);

	if let Some(identifier) = name {
		push_symbol(
			output,
			"function",
			module_prefix,
			identifier,
			&public_signature,
			file_path,
		);
	} else if is_default {
		push_symbol(
			output,
			"default_export",
			module_prefix,
			"default",
			&public_signature,
			file_path,
		);
	}

	cursor
}

#[allow(clippy::too_many_arguments)]
fn parse_class_export(
	source: &str,
	tokens: &[Token],
	export_start: usize,
	start_cursor: usize,
	is_default: bool,
	module_prefix: &[String],
	file_path: &Path,
	output: &mut Vec<ExportedSymbol>,
) -> usize {
	let mut cursor = start_cursor;
	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.is_ident(source, "abstract"))
	{
		cursor += 1;
	}
	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.is_ident(source, "class"))
	{
		cursor += 1;
	}

	let name = tokens
		.get(cursor)
		.filter(|tok| {
			tok.kind == TokenKind::Ident
				&& !tok.is_ident(source, "extends")
				&& !tok.is_ident(source, "implements")
		})
		.map(|tok| tok.text(source).to_string());
	if name.is_some() {
		cursor += 1;
	}

	let (stmt_end, after_stmt) = consume_block_or_statement(source, tokens, cursor);

	// JavaScript constructors can declare public fields through assignments.
	let signature = if matches!(
		file_path.extension().and_then(|ext| ext.to_str()),
		Some("ts" | "tsx" | "cts" | "mts")
	) && let Some(identifier) = &name
		&& let Some(block) = tokens.get(cursor..after_stmt)
		&& let Some(mut members) = class_members(source, block)
		&& let Some(open) = block.first()
	{
		let header = source.get(export_start..open.start).unwrap_or_default();
		let body = members.remove("constructor").map_or_else(
			|| "{}".to_string(),
			|(_, signature)| format!("{{ {signature} }}"),
		);
		for (member, (kind, signature)) in members {
			push_symbol(
				output,
				kind,
				module_prefix,
				format!("{identifier}::{member}"),
				signature,
				file_path,
			);
		}
		normalize_signature(&format!("{header}{body}"))
	} else {
		normalize_signature(source.get(export_start..stmt_end).unwrap_or_default())
	};

	if let Some(identifier) = name {
		push_symbol(
			output,
			"class",
			module_prefix,
			identifier,
			&signature,
			file_path,
		);
	} else if is_default {
		push_symbol(
			output,
			"default_export",
			module_prefix,
			"default",
			&signature,
			file_path,
		);
	}

	after_stmt
}

// Only split plain classes when every public member has an explicit contract.
// An inferred return or field may depend on private state, so keep the entire
// original declaration if any member cannot be accounted for.
type ClassMembers<'a> = BTreeMap<&'a str, (&'static str, &'a str)>;

fn class_members<'a>(source: &'a str, tokens: &[Token]) -> Option<ClassMembers<'a>> {
	let [open, body @ .., close] = tokens else {
		return None;
	};
	if open.kind != TokenKind::Punct('{') || close.kind != TokenKind::Punct('}') {
		return None;
	}
	let mut members = ClassMembers::new();
	let mut cursor = 0;
	while let Some(&start) = body.get(cursor) {
		let member_start = cursor;
		let private = start.is_ident(source, "private");
		if private || matches!(start.text(source), "public" | "protected") {
			cursor += 1;
			if body.get(cursor)?.newline_before {
				return None;
			}
		}
		if matches!(body.get(cursor)?.text(source), "readonly" | "async")
			&& body.get(cursor + 1)?.kind == TokenKind::Ident
		{
			cursor += 1;
		}
		let name = body.get(cursor)?;
		if name.kind != TokenKind::Ident || (name.start != start.start && name.newline_before) {
			return None;
		}
		cursor += 1;
		if body.get(cursor)?.kind == TokenKind::Punct('<') {
			cursor = skip_angle_brackets(body, cursor);
		}
		let constructor = name.is_ident(source, "constructor");
		let (kind, end) = if body.get(cursor)?.kind == TokenKind::Punct('(') {
			let (block_start, typed) = function_body_start(body, cursor)?;
			if !private && !constructor && !typed {
				return None;
			}
			let block = body.get(block_start)?;
			cursor = skip_balanced(body, block_start, '{', '}');
			("class_method", block.start)
		} else {
			if body.get(cursor)?.kind == TokenKind::Punct('?') {
				cursor += 1;
			}
			let marker = body.get(cursor)?.kind;
			if marker != TokenKind::Punct(':') && !(private && marker == TokenKind::Punct('=')) {
				return None;
			}
			// Require a terminator so a private field cannot swallow another member via ASI.
			while body.get(cursor)?.kind != TokenKind::Punct(';') {
				if body.get(cursor)?.newline_before {
					return None;
				}
				cursor += 1;
			}
			let end = body.get(cursor)?.end;
			cursor += 1;
			("class_field", end)
		};
		if !private || constructor {
			// A public default or type query can depend on a private member.
			if body
				.get(member_start..cursor)?
				.iter()
				.take_while(|t| t.start < end)
				.any(|t| t.is_ident(source, "this"))
			{
				return None;
			}
			let identifier = name.text(source);
			let signature = source.get(start.start..end)?.trim_end();
			if members.insert(identifier, (kind, signature)).is_some() {
				return None;
			}
		}
	}
	Some(members)
}

// Accept only a simple named, generic, or object return type before the body.
fn function_body_start(tokens: &[Token], params: usize) -> Option<(usize, bool)> {
	let mut cursor = skip_balanced(tokens, params, '(', ')');
	let typed = tokens.get(cursor)?.kind == TokenKind::Punct(':');
	if typed {
		cursor += 1;
		cursor = match tokens.get(cursor)?.kind {
			TokenKind::Ident if tokens.get(cursor + 1)?.kind == TokenKind::Punct('<') => {
				skip_angle_brackets(tokens, cursor + 1)
			}
			TokenKind::Ident => cursor + 1,
			TokenKind::Punct('{') => skip_balanced(tokens, cursor, '{', '}'),
			_ => return None,
		};
	}
	(tokens.get(cursor)?.kind == TokenKind::Punct('{')).then_some((cursor, typed))
}

#[allow(clippy::too_many_arguments)]
fn parse_named_block_export(
	source: &str,
	tokens: &[Token],
	export_start: usize,
	name_cursor: usize,
	item_kind: &str,
	module_prefix: &[String],
	file_path: &Path,
	output: &mut Vec<ExportedSymbol>,
) -> usize {
	let name = tokens
		.get(name_cursor)
		.filter(|tok| tok.kind == TokenKind::Ident)
		.map(|tok| tok.text(source).to_string());
	let cursor = if name.is_some() {
		name_cursor + 1
	} else {
		name_cursor
	};
	let (stmt_end, after_stmt) = consume_block_or_statement(source, tokens, cursor);
	if let Some(identifier) = name {
		let signature = normalize_signature(source.get(export_start..stmt_end).unwrap_or_default());
		push_symbol(
			output,
			item_kind,
			module_prefix,
			identifier,
			&signature,
			file_path,
		);
	}
	after_stmt
}

fn parse_namespace_export(
	source: &str,
	tokens: &[Token],
	export_start: usize,
	name_cursor: usize,
	module_prefix: &[String],
	file_path: &Path,
	output: &mut Vec<ExportedSymbol>,
) -> usize {
	let name = tokens
		.get(name_cursor)
		.and_then(|tok| token_export_name(source, *tok));
	let cursor = if name.is_some() {
		name_cursor + 1
	} else {
		name_cursor
	};
	let (stmt_end, after_stmt) = consume_block_or_statement(source, tokens, cursor);
	if let Some(identifier) = name {
		let signature = normalize_signature(source.get(export_start..stmt_end).unwrap_or_default());
		push_symbol(
			output,
			"namespace",
			module_prefix,
			identifier,
			&signature,
			file_path,
		);
	}
	after_stmt
}

fn consume_block_or_statement(source: &str, tokens: &[Token], mut cursor: usize) -> (usize, usize) {
	let mut last_end = tokens
		.get(cursor.saturating_sub(1))
		.map_or(0, |tok| tok.end);

	while let Some(&tok) = tokens.get(cursor) {
		match tok.kind {
			TokenKind::Punct('{') => {
				let after_block = skip_balanced(tokens, cursor, '{', '}');
				let end = tokens
					.get(after_block.saturating_sub(1))
					.map_or(tok.end, |end_tok| end_tok.end);
				return (end, after_block);
			}
			TokenKind::Punct('(') => {
				cursor = skip_balanced(tokens, cursor, '(', ')');
				last_end = tokens
					.get(cursor.saturating_sub(1))
					.map_or(last_end, |end_tok| end_tok.end);
			}
			TokenKind::Punct('[') => {
				cursor = skip_balanced(tokens, cursor, '[', ']');
				last_end = tokens
					.get(cursor.saturating_sub(1))
					.map_or(last_end, |end_tok| end_tok.end);
			}
			TokenKind::Punct(';') => {
				return (tok.end, cursor + 1);
			}
			_ => {
				if tok.newline_before && tok.is_ident(source, "export") {
					return (last_end, cursor);
				}
				last_end = tok.end;
				cursor += 1;
			}
		}
	}

	(last_end, cursor)
}

fn consume_statement_end(source: &str, tokens: &[Token], mut cursor: usize) -> (usize, usize) {
	let mut prev: Option<Token> = tokens.get(cursor.saturating_sub(1)).copied();
	let mut last_end = prev.map_or(0, |tok| tok.end);

	while let Some(&tok) = tokens.get(cursor) {
		if tok.newline_before
			&& let Some(prev_tok) = prev
			&& !is_line_continuation_prev(prev_tok)
			&& !is_line_continuation_next(source, tok)
		{
			return (last_end, cursor);
		}

		match tok.kind {
			TokenKind::Punct(';') => {
				return (tok.end, cursor + 1);
			}
			TokenKind::Punct('{') => {
				cursor = skip_balanced(tokens, cursor, '{', '}');
				prev = tokens.get(cursor.saturating_sub(1)).copied();
				last_end = prev.map_or(last_end, |end_tok| end_tok.end);
			}
			TokenKind::Punct('(') => {
				cursor = skip_balanced(tokens, cursor, '(', ')');
				prev = tokens.get(cursor.saturating_sub(1)).copied();
				last_end = prev.map_or(last_end, |end_tok| end_tok.end);
			}
			TokenKind::Punct('[') => {
				cursor = skip_balanced(tokens, cursor, '[', ']');
				prev = tokens.get(cursor.saturating_sub(1)).copied();
				last_end = prev.map_or(last_end, |end_tok| end_tok.end);
			}
			_ => {
				prev = Some(tok);
				last_end = tok.end;
				cursor += 1;
			}
		}
	}

	(last_end, cursor)
}

fn is_line_continuation_prev(token: Token) -> bool {
	matches!(
		token.kind,
		TokenKind::Arrow
			| TokenKind::Spread
			| TokenKind::Punct(
				'=' | ':'
					| ',' | '.' | '+'
					| '-' | '*' | '/'
					| '%' | '&' | '|'
					| '^' | '?' | '!'
					| '~' | '<' | '('
					| '[' | '{'
			)
	)
}

fn is_line_continuation_next(source: &str, token: Token) -> bool {
	matches!(
		token.kind,
		TokenKind::Arrow | TokenKind::Punct('.' | '?' | ':' | '|' | '&' | '=' | ',' | ')')
	) || (token.kind == TokenKind::Ident
		&& matches!(
			token.text(source),
			"as" | "satisfies" | "extends" | "implements" | "in" | "instanceof"
		))
}

fn skip_import_attributes(source: &str, tokens: &[Token], mut cursor: usize) -> usize {
	if tokens
		.get(cursor)
		.is_some_and(|tok| tok.is_ident(source, "with") || tok.is_ident(source, "assert"))
		&& tokens
			.get(cursor + 1)
			.is_some_and(|tok| tok.kind == TokenKind::Punct('{'))
	{
		cursor = skip_balanced(tokens, cursor + 1, '{', '}');
	}
	cursor
}

fn consume_optional_semicolon(
	tokens: &[Token],
	cursor: usize,
	fallback_end: usize,
) -> (usize, usize) {
	if let Some(semi) = tokens
		.get(cursor)
		.filter(|tok| tok.kind == TokenKind::Punct(';'))
	{
		return (semi.end, cursor + 1);
	}
	let end = tokens
		.get(cursor.saturating_sub(1))
		.map_or(fallback_end, |tok| tok.end);
	(end, cursor)
}

fn skip_balanced(tokens: &[Token], start: usize, open: char, close: char) -> usize {
	let mut depth = 0usize;
	let mut cursor = start;
	while let Some(&tok) = tokens.get(cursor) {
		if tok.kind == TokenKind::Punct(open) {
			depth += 1;
		} else if tok.kind == TokenKind::Punct(close) {
			depth = depth.saturating_sub(1);
			if depth == 0 {
				return cursor + 1;
			}
		}
		cursor += 1;
	}
	cursor
}

fn skip_angle_brackets(tokens: &[Token], start: usize) -> usize {
	let mut depth = 0usize;
	let mut cursor = start;
	while let Some(&tok) = tokens.get(cursor) {
		match tok.kind {
			TokenKind::Punct('<') => depth += 1,
			TokenKind::Punct('>') => {
				depth = depth.saturating_sub(1);
				if depth == 0 {
					return cursor + 1;
				}
			}
			TokenKind::Punct('(') => cursor = skip_balanced(tokens, cursor, '(', ')') - 1,
			TokenKind::Punct('{') => cursor = skip_balanced(tokens, cursor, '{', '}') - 1,
			TokenKind::Punct('[') => cursor = skip_balanced(tokens, cursor, '[', ']') - 1,
			_ => {}
		}
		cursor += 1;
	}
	cursor
}

fn collect_variable_binding_names(source: &str, tokens: &[Token], output: &mut Vec<String>) {
	let mut cursor = 0usize;
	let mut start = 0usize;
	let mut depth = 0usize;

	while let Some(&tok) = tokens.get(cursor) {
		match tok.kind {
			TokenKind::Punct('{' | '(' | '[') => depth += 1,
			TokenKind::Punct('}' | ')' | ']') => depth = depth.saturating_sub(1),
			TokenKind::Punct(',') if depth == 0 => {
				if let Some(slice) = tokens.get(start..cursor) {
					collect_declarator_pattern(source, slice, output);
				}
				start = cursor + 1;
			}
			_ => {}
		}
		cursor += 1;
	}

	if let Some(slice) = tokens.get(start..)
		&& !slice.is_empty()
	{
		collect_declarator_pattern(source, slice, output);
	}
}

fn collect_declarator_pattern(source: &str, tokens: &[Token], output: &mut Vec<String>) {
	let Some(&first) = tokens.first() else {
		return;
	};
	match first.kind {
		TokenKind::Ident => output.push(first.text(source).to_string()),
		TokenKind::Punct('{') => {
			let after = skip_balanced(tokens, 0, '{', '}');
			let inner = tokens.get(1..after.saturating_sub(1)).unwrap_or_default();
			collect_object_pattern_names(source, inner, output);
		}
		TokenKind::Punct('[') => {
			let after = skip_balanced(tokens, 0, '[', ']');
			let inner = tokens.get(1..after.saturating_sub(1)).unwrap_or_default();
			collect_array_pattern_names(source, inner, output);
		}
		_ => {}
	}
}

fn collect_object_pattern_names(source: &str, tokens: &[Token], output: &mut Vec<String>) {
	let mut start = 0usize;
	let mut depth = 0usize;
	for (index, &tok) in tokens.iter().enumerate() {
		match tok.kind {
			TokenKind::Punct('{' | '(' | '[') => depth += 1,
			TokenKind::Punct('}' | ')' | ']') => depth = depth.saturating_sub(1),
			TokenKind::Punct(',') if depth == 0 => {
				if let Some(entry) = tokens.get(start..index) {
					collect_object_pattern_entry(source, entry, output);
				}
				start = index + 1;
			}
			_ => {}
		}
	}
	if let Some(entry) = tokens.get(start..)
		&& !entry.is_empty()
	{
		collect_object_pattern_entry(source, entry, output);
	}
}

fn collect_object_pattern_entry(source: &str, entry: &[Token], output: &mut Vec<String>) {
	let Some(&first) = entry.first() else {
		return;
	};
	if first.kind == TokenKind::Spread {
		if let Some(rest) = entry.get(1..) {
			collect_declarator_pattern(source, rest, output);
		}
		return;
	}

	let mut depth = 0usize;
	for (index, &tok) in entry.iter().enumerate() {
		match tok.kind {
			TokenKind::Punct('{' | '(' | '[') => depth += 1,
			TokenKind::Punct('}' | ')' | ']') => depth = depth.saturating_sub(1),
			TokenKind::Punct(':') if depth == 0 => {
				if let Some(value_pattern) = entry.get(index + 1..) {
					collect_declarator_pattern(source, value_pattern, output);
				}
				return;
			}
			TokenKind::Punct('=') if depth == 0 => break,
			_ => {}
		}
	}

	if first.kind == TokenKind::Ident {
		output.push(first.text(source).to_string());
	}
}

fn collect_array_pattern_names(source: &str, tokens: &[Token], output: &mut Vec<String>) {
	let mut start = 0usize;
	let mut depth = 0usize;
	for (index, &tok) in tokens.iter().enumerate() {
		match tok.kind {
			TokenKind::Punct('{' | '(' | '[') => depth += 1,
			TokenKind::Punct('}' | ')' | ']') => depth = depth.saturating_sub(1),
			TokenKind::Punct(',') if depth == 0 => {
				if let Some(entry) = tokens.get(start..index) {
					collect_array_pattern_entry(source, entry, output);
				}
				start = index + 1;
			}
			_ => {}
		}
	}
	if let Some(entry) = tokens.get(start..)
		&& !entry.is_empty()
	{
		collect_array_pattern_entry(source, entry, output);
	}
}

fn collect_array_pattern_entry(source: &str, entry: &[Token], output: &mut Vec<String>) {
	let active = if entry
		.first()
		.is_some_and(|tok| tok.kind == TokenKind::Spread)
	{
		entry.get(1..).unwrap_or_default()
	} else {
		entry
	};
	collect_declarator_pattern(source, active, output);
}

fn token_export_name(source: &str, token: Token) -> Option<String> {
	match token.kind {
		TokenKind::Ident => Some(token.text(source).to_string()),
		TokenKind::String => Some(unquote_string(token.text(source))),
		_ => None,
	}
}

fn unquote_string(raw: &str) -> String {
	if raw.len() >= 2 {
		let trimmed = raw.get(1..raw.len() - 1).unwrap_or_default();
		return trimmed.to_string();
	}
	raw.to_string()
}

fn tokenize(source: &str) -> Vec<Token> {
	let bytes = source.as_bytes();
	let mut tokens = Vec::new();
	let mut pos = 0usize;
	let mut newline_before = false;

	while let Some(&byte) = bytes.get(pos) {
		match byte {
			b' ' | b'\t' | b'\x0b' | b'\x0c' => {
				pos += 1;
			}
			b'\n' | b'\r' => {
				newline_before = true;
				pos += 1;
			}
			b'/' if bytes.get(pos + 1) == Some(&b'/') => {
				pos += 2;
				while let Some(&ch) = bytes.get(pos) {
					pos += 1;
					if ch == b'\n' {
						newline_before = true;
						break;
					}
				}
			}
			b'/' if bytes.get(pos + 1) == Some(&b'*') => {
				pos += 2;
				while let Some(&ch) = bytes.get(pos) {
					if ch == b'\n' {
						newline_before = true;
					}
					if ch == b'*' && bytes.get(pos + 1) == Some(&b'/') {
						pos += 2;
						break;
					}
					pos += 1;
				}
			}
			b'\'' | b'"' => {
				let start = pos;
				pos = scan_quoted_string(bytes, pos, byte);
				tokens.push(Token {
					kind: TokenKind::String,
					start,
					end: pos,
					newline_before,
				});
				newline_before = false;
			}
			b'`' => {
				let start = pos;
				pos = scan_template_literal(bytes, pos);
				tokens.push(Token {
					kind: TokenKind::Template,
					start,
					end: pos,
					newline_before,
				});
				newline_before = false;
			}
			b'/' => {
				if can_start_regex(source, tokens.last().copied())
					&& bytes.get(pos + 1) != Some(&b'>')
					&& let Some(end) = scan_regex_literal(bytes, pos)
				{
					tokens.push(Token {
						kind: TokenKind::Regex,
						start: pos,
						end,
						newline_before,
					});
					pos = end;
					newline_before = false;
					continue;
				}
				tokens.push(Token {
					kind: TokenKind::Punct('/'),
					start: pos,
					end: pos + 1,
					newline_before,
				});
				pos += 1;
				newline_before = false;
			}
			b'=' if bytes.get(pos + 1) == Some(&b'>') => {
				tokens.push(Token {
					kind: TokenKind::Arrow,
					start: pos,
					end: pos + 2,
					newline_before,
				});
				pos += 2;
				newline_before = false;
			}
			b'.' if bytes.get(pos + 1) == Some(&b'.') && bytes.get(pos + 2) == Some(&b'.') => {
				tokens.push(Token {
					kind: TokenKind::Spread,
					start: pos,
					end: pos + 3,
					newline_before,
				});
				pos += 3;
				newline_before = false;
			}
			b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
				let start = pos;
				pos += 1;
				while let Some(&ch) = bytes.get(pos) {
					if ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'$') {
						pos += 1;
					} else if ch >= 0x80 {
						let Some(remaining) = source.get(pos..) else {
							break;
						};
						let Some(unicode_ch) = remaining.chars().next() else {
							break;
						};
						if unicode_ch.is_alphanumeric() {
							pos += unicode_ch.len_utf8();
						} else {
							break;
						}
					} else {
						break;
					}
				}
				tokens.push(Token {
					kind: TokenKind::Ident,
					start,
					end: pos,
					newline_before,
				});
				newline_before = false;
			}
			b'0'..=b'9' => {
				let start = pos;
				pos += 1;
				while let Some(&ch) = bytes.get(pos) {
					if ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'.') {
						pos += 1;
					} else {
						break;
					}
				}
				tokens.push(Token {
					kind: TokenKind::Other,
					start,
					end: pos,
					newline_before,
				});
				newline_before = false;
			}
			byte if byte >= 0x80 => {
				let start = pos;
				let Some(remaining) = source.get(pos..) else {
					break;
				};
				let Some(first_ch) = remaining.chars().next() else {
					break;
				};
				pos += first_ch.len_utf8();
				if first_ch.is_alphabetic() {
					while let Some(rem) = source.get(pos..) {
						let Some(ch) = rem.chars().next() else {
							break;
						};
						if ch.is_alphanumeric() || matches!(ch, '_' | '$') {
							pos += ch.len_utf8();
						} else {
							break;
						}
					}
					tokens.push(Token {
						kind: TokenKind::Ident,
						start,
						end: pos,
						newline_before,
					});
				} else {
					tokens.push(Token {
						kind: TokenKind::Other,
						start,
						end: pos,
						newline_before,
					});
				}
				newline_before = false;
			}
			_ => {
				tokens.push(Token {
					kind: TokenKind::Punct(byte as char),
					start: pos,
					end: pos + 1,
					newline_before,
				});
				pos += 1;
				newline_before = false;
			}
		}
	}

	tokens
}

fn can_start_regex(source: &str, prev: Option<Token>) -> bool {
	let Some(prev_tok) = prev else {
		return true;
	};
	match prev_tok.kind {
		TokenKind::Arrow | TokenKind::Spread => true,
		TokenKind::Punct(ch) => !matches!(ch, ')' | ']' | '}' | '<'),
		TokenKind::Ident => {
			matches!(
				prev_tok.text(source),
				"return"
					| "case" | "throw"
					| "in" | "of" | "typeof"
					| "void" | "delete"
					| "new" | "yield"
					| "await" | "else"
					| "do" | "default"
			)
		}
		_ => false,
	}
}

fn scan_quoted_string(bytes: &[u8], start: usize, quote: u8) -> usize {
	let mut pos = start + 1;
	while let Some(&ch) = bytes.get(pos) {
		if ch == b'\\' {
			pos = (pos + 2).min(bytes.len());
			continue;
		}
		pos += 1;
		if ch == quote {
			break;
		}
	}
	pos
}

fn scan_template_literal(bytes: &[u8], start: usize) -> usize {
	let mut pos = start + 1;
	while let Some(&ch) = bytes.get(pos) {
		if ch == b'\\' {
			pos = (pos + 2).min(bytes.len());
			continue;
		}
		if ch == b'`' {
			return pos + 1;
		}
		if ch == b'$' && bytes.get(pos + 1) == Some(&b'{') {
			pos = scan_template_expression(bytes, pos + 2);
			continue;
		}
		pos += 1;
	}
	pos
}

fn scan_template_expression(bytes: &[u8], mut pos: usize) -> usize {
	let mut brace_depth = 1usize;
	while let Some(&ch) = bytes.get(pos) {
		match ch {
			b'\'' | b'"' => pos = scan_quoted_string(bytes, pos, ch),
			b'`' => pos = scan_template_literal(bytes, pos),
			b'/' if bytes.get(pos + 1) == Some(&b'/') => {
				pos += 2;
				while let Some(&c) = bytes.get(pos) {
					pos += 1;
					if c == b'\n' {
						break;
					}
				}
			}
			b'/' if bytes.get(pos + 1) == Some(&b'*') => {
				pos += 2;
				while let Some(&c) = bytes.get(pos) {
					if c == b'*' && bytes.get(pos + 1) == Some(&b'/') {
						pos += 2;
						break;
					}
					pos += 1;
				}
			}
			b'{' => {
				brace_depth += 1;
				pos += 1;
			}
			b'}' => {
				brace_depth = brace_depth.saturating_sub(1);
				pos += 1;
				if brace_depth == 0 {
					return pos;
				}
			}
			_ => pos += 1,
		}
	}
	pos
}

fn scan_regex_literal(bytes: &[u8], start: usize) -> Option<usize> {
	let mut pos = start + 1;
	let mut in_class = false;
	while let Some(&ch) = bytes.get(pos) {
		match ch {
			b'\n' | b'\r' => return None,
			b'\\' => {
				if pos + 1 >= bytes.len() {
					return None;
				}
				pos += 2;
			}
			b'[' => {
				in_class = true;
				pos += 1;
			}
			b']' => {
				in_class = false;
				pos += 1;
			}
			b'/' if !in_class => {
				pos += 1;
				while bytes.get(pos).is_some_and(u8::is_ascii_alphabetic) {
					pos += 1;
				}
				return Some(pos);
			}
			_ => pos += 1,
		}
	}
	None
}

#[cfg(test)]
#[path = "__tests__/parser_tests.rs"]
mod tests;
