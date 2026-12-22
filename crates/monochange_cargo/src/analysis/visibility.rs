use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::path::Path;

use monochange_core::PackageSnapshot;

use super::is_public;
use super::is_rust_source_file;
use super::sources::SourceCache;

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
	cache: &SourceCache,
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
	let Some(root) = sources()
		.find(|file| file.path == Path::new("src/lib.rs"))
		.and_then(|file| cache.references(file))
	else {
		return BTreeSet::new();
	};
	let mut hidden = root
		.private_modules
		.iter()
		.filter_map(|module| {
			candidates
				.get(module.name.as_str())
				.map(|path| (module.name.as_str(), *path))
		})
		.collect::<BTreeMap<_, _>>();
	hidden.retain(|name, _| {
		!root.mentions.contain(name)
			&& !root.private_modules.iter().any(|module| {
				!candidates.contains_key(module.name.as_str()) && module.mentions.contain(name)
			})
	});
	for file in sources() {
		if hidden.is_empty() {
			break;
		}
		if file.path == Path::new("src/lib.rs")
			|| !hidden
				.iter()
				.any(|(name, path)| *path != file.path && file.contents.contains(name))
		{
			continue;
		}
		let Some(sibling) = cache.references(file) else {
			return BTreeSet::new();
		};
		hidden.retain(|name, _| !sibling.mention(name));
	}
	hidden.into_values().collect()
}
