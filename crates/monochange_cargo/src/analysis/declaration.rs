use std::collections::BTreeSet;

use monochange_core::ApiConfidence;
use monochange_core::BumpSeverity;
use monochange_core::SemanticAnalysisCompleteness;
use monochange_core::SemanticAnalysisOutcome;
use monochange_core::SemanticAnalyzerEvidence;
use monochange_core::SemanticChangeAssessment;
use quote::quote;
use syn::parse::Parser as _;
use syn::punctuated::Punctuated;

use super::PublicSymbol;
use super::RetainedAttribute;
use super::render_signature;

pub(super) fn assessment(
	before: &PublicSymbol,
	after: &PublicSymbol,
) -> Option<SemanticChangeAssessment> {
	let (outcome, bump, reason) = match after.item_kind.as_str() {
		"struct" | "enum"
			if before.signature_without_attrs == after.signature_without_attrs
				&& adds_schema_derive(&before.outer_attributes, &after.outer_attributes) =>
		{
			(
				SemanticAnalysisOutcome::Additive,
				BumpSeverity::Minor,
				"adds only the schemars::JsonSchema derive",
			)
		}
		_ if before.outer_attributes != after.outer_attributes => return None,
		"function" | "associated_item" if same_parameters(before, after)? => {
			(
				SemanticAnalysisOutcome::Compatible,
				BumpSeverity::Patch,
				"changes only positional parameter names or a trailing comma",
			)
		}
		"enum" => {
			let old = enum_declaration(&before.signature)?;
			let new = enum_declaration(&after.signature)?;
			if render_signature(&old) == render_signature(&new) {
				(
					SemanticAnalysisOutcome::Compatible,
					BumpSeverity::Patch,
					"changes only trailing commas",
				)
			} else if old.variants.len() == new.variants.len() {
				if !only_error_messages(&before.outer_attributes, old, new) {
					return None;
				}
				(
					SemanticAnalysisOutcome::Compatible,
					BumpSeverity::Patch,
					"changes only thiserror display text. Review callers and snapshots that match the message",
				)
			} else if extends_error_codes(old, new) {
				(
					SemanticAnalysisOutcome::Additive,
					BumpSeverity::Minor,
					"adds unit variants with fresh explicit codes to a non-exhaustive repr(u32) enum",
				)
			} else {
				return None;
			}
		}
		_ => return None,
	};

	Some(SemanticChangeAssessment::new(
		outcome,
		bump,
		ApiConfidence::Medium,
		SemanticAnalyzerEvidence::new(
			"cargo/public-api",
			"monochange",
			SemanticAnalysisCompleteness::Partial,
			format!(
				"{} `{}` {reason}. Syntax analysis does not expand macros.",
				after.item_kind, after.item_path
			),
		),
	))
}

/// Compare attributes in place. Flattening derives into a set would lose their
/// ordering and could mistake a move across a feature gate for an addition.
fn adds_schema_derive(before: &[RetainedAttribute], after: &[RetainedAttribute]) -> bool {
	let common = before.iter().zip(after).take_while(|(a, b)| a == b).count();
	let Some((added, rest)) = after.split_at(common).1.split_first() else {
		return false;
	};
	let previous = before.split_at(common).1;
	if previous == rest {
		return added.rendered == quote!(#[derive(schemars::JsonSchema)]).to_string()
			|| added.rendered
				== quote!(#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))])
					.to_string();
	}
	let Some((original, tail)) = previous.split_first() else {
		return false;
	};
	let (Some(old), Some(mut new)) = (derive_paths(original), derive_paths(added)) else {
		return false;
	};
	let schema = quote!(schemars::JsonSchema).to_string();
	if tail != rest || new.len() != old.len() + 1 {
		return false;
	}
	new.retain(|path| path != &schema);
	old == new
}

fn derive_paths(attr: &RetainedAttribute) -> Option<Vec<String>> {
	let attrs = syn::Attribute::parse_outer.parse_str(&attr.rendered).ok()?;
	let attr = attrs.first()?;
	if !attr.path().is_ident("derive") {
		return None;
	}
	let paths = attr
		.parse_args_with(Punctuated::<syn::Path, syn::Token![,]>::parse_terminated)
		.ok()?;
	Some(paths.iter().map(render_signature).collect())
}

fn binding_name(input: &syn::FnArg) -> Option<&syn::Ident> {
	if let syn::FnArg::Typed(arg) = input
		&& let syn::Pat::Ident(binding) = arg.pat.as_ref()
		&& binding.subpat.is_none()
	{
		return Some(&binding.ident);
	}
	None
}

fn same_parameters(before: &PublicSymbol, after: &PublicSymbol) -> Option<bool> {
	if after.item_kind == "associated_item" {
		let mut old = syn::parse_str::<syn::ItemImpl>(&before.signature).ok()?;
		let mut new = syn::parse_str::<syn::ItemImpl>(&after.signature).ok()?;
		normalize_parameters(inherent_method(&mut old)?, inherent_method(&mut new)?)?;
		// Compare the entire impl so its bounds and attributes remain significant.
		return Some(render_signature(&old) == render_signature(&new));
	}
	let mut old = syn::parse_str::<syn::Signature>(&before.signature).ok()?;
	let mut new = syn::parse_str::<syn::Signature>(&after.signature).ok()?;
	normalize_parameters(&mut old, &mut new)?;
	Some(render_signature(&old) == render_signature(&new))
}

fn inherent_method(block: &mut syn::ItemImpl) -> Option<&mut syn::Signature> {
	match block.items.as_mut_slice() {
		[syn::ImplItem::Fn(method)] if block.trait_.is_none() && super::is_public(&method.vis) => {
			Some(&mut method.sig)
		}
		_ => None,
	}
}

fn normalize_parameters(old: &mut syn::Signature, new: &mut syn::Signature) -> Option<()> {
	if old.variadic.is_some() || new.variadic.is_some() {
		return None;
	}
	old.inputs.pop_punct();
	new.inputs.pop_punct();
	let previous_names = old
		.inputs
		.iter()
		.filter_map(binding_name)
		.collect::<BTreeSet<_>>();
	for (previous, current) in old.inputs.iter().zip(&mut new.inputs) {
		if let Some(name) = binding_name(previous)
			&& let syn::FnArg::Typed(arg) = current
			&& let syn::Pat::Ident(binding) = arg.pat.as_mut()
			&& binding.subpat.is_none()
			&& name != &binding.ident
		{
			// A previous name in another position may indicate a reorder,
			// even when two arguments have the same type.
			if previous_names.contains(&binding.ident) {
				return None;
			}
			binding.ident = name.clone();
		}
	}
	Some(())
}

fn enum_declaration(source: &str) -> Option<syn::ItemEnum> {
	let mut item = syn::parse_str::<syn::ItemEnum>(source).ok()?;
	item.variants.pop_punct();
	for variant in &mut item.variants {
		if let syn::Fields::Named(fields) = &mut variant.fields {
			fields.named.pop_punct();
		}
	}
	Some(item)
}

/// Only erase standalone message literals. Formatting a generic field can
/// introduce a new trait bound, so keep those declarations conservative.
fn only_error_messages(
	attrs: &[RetainedAttribute],
	mut old: syn::ItemEnum,
	mut new: syn::ItemEnum,
) -> bool {
	let derive = quote!(thiserror::Error).to_string();
	if old.generics.type_params().next().is_some()
		|| !attrs
			.iter()
			.any(|attr| derive_paths(attr).is_some_and(|paths| paths.contains(&derive)))
	{
		return false;
	}
	for item in [&mut old, &mut new] {
		for attr in item
			.variants
			.iter_mut()
			.flat_map(|variant| &mut variant.attrs)
		{
			if let syn::Meta::List(list) = &mut attr.meta
				&& list.path.is_ident("error")
				&& list.parse_args::<syn::LitStr>().is_ok()
			{
				list.tokens = quote!("");
			}
		}
	}
	render_signature(&old) == render_signature(&new)
}

/// Explicit values let us prove that inserting a variant anywhere leaves
/// all existing codes intact without evaluating Rust expressions.
fn extends_error_codes(mut old: syn::ItemEnum, mut new: syn::ItemEnum) -> bool {
	let non_exhaustive = old
		.attrs
		.iter()
		.any(|attr| matches!(&attr.meta, syn::Meta::Path(path) if path.is_ident("non_exhaustive")));
	let repr_u32 = old.attrs.iter().any(|attr| {
		attr.path().is_ident("repr")
			&& attr
				.parse_args::<syn::Ident>()
				.is_ok_and(|repr| repr == "u32")
	});
	if old.variants.len() >= new.variants.len() || !non_exhaustive || !repr_u32 {
		return false;
	}
	let previous = std::mem::take(&mut old.variants);
	let current = std::mem::take(&mut new.variants);
	if render_signature(&old) != render_signature(&new) {
		return false;
	}
	let mut names = BTreeSet::new();
	let mut codes = BTreeSet::new();
	let mut remaining = previous.iter().peekable();
	for variant in &current {
		let Some((_, syn::Expr::Lit(expr))) = &variant.discriminant else {
			return false;
		};
		let syn::Lit::Int(value) = &expr.lit else {
			return false;
		};
		if !variant.attrs.is_empty()
			|| !expr.attrs.is_empty()
			|| !matches!(variant.fields, syn::Fields::Unit)
			|| !names.insert(&variant.ident)
			|| !value
				.base10_parse::<u32>()
				.is_ok_and(|code| codes.insert(code))
		{
			return false;
		}
		if let Some(existing) = remaining.next_if(|v| v.ident == variant.ident)
			&& render_signature(existing) != render_signature(variant)
		{
			return false;
		}
	}
	remaining.next().is_none()
}

#[cfg(test)]
#[path = "__tests__/declaration_tests.rs"]
mod tests;
