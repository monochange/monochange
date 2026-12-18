use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::path::Path;

use monochange_core::PackageSnapshot;
use syn::visit_mut::VisitMut;

use super::is_public;
use super::is_rust_source_file;

/// A foreign type can have inherent methods too, e.g. a wasm-bindgen handle.
pub(super) fn local_types(items: &[syn::Item]) -> BTreeMap<syn::Ident, bool> {
	let mut owners = BTreeMap::new();
	let mut record = |name: &syn::Ident, visibility: &syn::Visibility| {
		let public = owners.entry(name.clone()).or_insert(false);
		*public |= is_public(visibility);
	};
	for item in items {
		match item {
			syn::Item::Struct(item) => record(&item.ident, &item.vis),
			syn::Item::Enum(item) => record(&item.ident, &item.vis),
			syn::Item::Union(item) => record(&item.ident, &item.vis),
			syn::Item::ForeignMod(block) => {
				for item in &block.items {
					if let syn::ForeignItem::Type(item) = item {
						record(&item.ident, &item.vis);
					}
				}
			}
			_ => {}
		}
	}
	owners
}

pub(super) fn owner_visibility(
	block: &syn::ItemImpl,
	owners: &BTreeMap<syn::Ident, bool>,
) -> Option<bool> {
	let syn::Type::Path(ty) = block.self_ty.as_ref() else {
		return None;
	};
	let mut segments = ty.path.segments.iter();
	let name = &segments.next_back()?.ident;
	if ty.qself.is_some() || ty.path.leading_colon.is_some() {
		return None;
	}
	match segments.next() {
		None => owners.get(name).copied(),
		Some(prefix) if prefix.ident == "self" && segments.next().is_none() => {
			owners.get(name).copied()
		}
		_ => None,
	}
}

/// Limit pruning to direct, ordinary out-of-line library modules. Consult
/// unchanged files too: a facade can expose an otherwise private module.
pub(super) fn private_files<'a>(
	snapshot: &'a PackageSnapshot,
	skip: &HashSet<&Path>,
) -> BTreeSet<&'a Path> {
	let sources = || {
		snapshot
			.files
			.iter()
			.filter(|file| is_rust_source_file(file))
	};
	let mut candidates = BTreeMap::new();
	for file in sources() {
		let path = file.path.as_path();
		if path.parent() == Some(Path::new("src"))
			&& !skip.contains(path)
			&& let Some(name) = path.file_stem().and_then(|stem| stem.to_str())
			&& !matches!(name, "lib" | "main")
		{
			candidates.insert(name, path);
		}
	}
	if candidates.is_empty() {
		return BTreeSet::new();
	}
	let Some(mut root) = sources()
		.find(|file| file.path == Path::new("src/lib.rs"))
		.and_then(|file| syn::parse_file(&file.contents).ok())
	else {
		return BTreeSet::new();
	};
	let mut hidden = Unreferenced::default();
	root.items.retain(|item| {
		if let syn::Item::Mod(module) = item
			&& module.content.is_none()
			&& !is_public(&module.vis)
			&& module
				.attrs
				.iter()
				.all(|attr| attr.path().is_ident("cfg") || attr.path().is_ident("doc"))
			&& let Some(path) = candidates.get(module.ident.to_string().as_str())
		{
			hidden.files.insert(module.ident.to_string(), path);
			return false;
		}
		true
	});
	hidden.visit_file_mut(&mut root);
	for file in sources() {
		if hidden.files.is_empty() {
			break;
		}
		if file.path == Path::new("src/lib.rs")
			|| !hidden
				.files
				.iter()
				.any(|(name, path)| *path != file.path && file.contents.contains(name))
		{
			continue;
		}
		let Ok(mut sibling) = syn::parse_file(&file.contents) else {
			return BTreeSet::new();
		};
		hidden.visit_file_mut(&mut sibling);
	}
	hidden.files.into_values().collect()
}

#[derive(Default)]
struct Unreferenced<'a> {
	files: BTreeMap<String, &'a Path>,
}

impl VisitMut for Unreferenced<'_> {
	fn visit_ident_mut(&mut self, ident: &mut syn::Ident) {
		self.files.remove(&ident.to_string());
	}

	fn visit_attribute_mut(&mut self, attr: &mut syn::Attribute) {
		if attr.path().is_ident("path") || attr.path().is_ident("cfg_attr") {
			let attribute = super::render_signature(attr);
			self.files
				.retain(|name, _| !attribute.contains(&format!("{name}.rs")));
		}
	}

	// A call in a function body does not export the called module. An
	// import, alias, return type, or other declaration can expose its items.
	fn visit_block_mut(&mut self, _: &mut syn::Block) {}

	fn visit_item_macro_mut(&mut self, _: &mut syn::ItemMacro) {
		// Invocations in item position may synthesize re-exports.
		self.files.clear();
	}
}
