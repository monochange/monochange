use std::collections::BTreeMap;
use std::collections::BTreeSet;

use syn::visit_mut::VisitMut as _;

use super::render_signature;

/// A leaf keeps its source path as well as the name it exports. A change
/// from `a::T as U` to `b::T as U` can change the underlying type.
pub(super) struct UseLeaf {
	path: Vec<syn::Ident>,
	alias: Option<syn::Ident>,
	glob: bool,
}

impl UseLeaf {
	pub(super) fn spelling(&self, item: &syn::ItemUse) -> String {
		let alias = self.alias.as_ref().map(|name| quote::quote!(as #name));
		let path = syn::Path {
			leading_colon: item
				.leading_colon
				.as_ref()
				.map(|_| syn::token::PathSep::default()),
			segments: self
				.path
				.iter()
				.cloned()
				.map(syn::PathSegment::from)
				.collect(),
		};
		if self.glob {
			render_signature(&quote::quote!(#path :: *))
		} else {
			render_signature(&quote::quote!(#path #alias))
		}
	}
}

pub(super) fn leaves(tree: &syn::UseTree) -> Vec<UseLeaf> {
	let mut output = Vec::new();
	flatten(tree, &mut Vec::new(), &mut output);
	output
}

fn flatten(tree: &syn::UseTree, prefix: &mut Vec<syn::Ident>, output: &mut Vec<UseLeaf>) {
	let (name, alias) = match tree {
		syn::UseTree::Path(path) => {
			prefix.push(path.ident.clone());
			flatten(&path.tree, prefix, output);
			prefix.pop();
			return;
		}
		syn::UseTree::Group(group) => {
			for tree in &group.items {
				flatten(tree, prefix, output);
			}
			return;
		}
		syn::UseTree::Name(name) => (Some(&name.ident), None),
		syn::UseTree::Rename(rename) => (Some(&rename.ident), Some(rename.rename.clone())),
		syn::UseTree::Glob(_) => (None, None),
	};
	let mut path = prefix.clone();
	if let Some(ident) = name
		&& (ident != "self" || path.is_empty())
	{
		path.push(ident.clone());
	}
	output.push(UseLeaf {
		path,
		alias,
		glob: name.is_none(),
	});
}

/// Only expand explicit, unconditional standard-library imports in
/// type positions. Globs, collisions, and local definitions provide no proof
/// of identity. Each inline module builds its own scope.
pub(super) fn normalize_type_paths(items: &mut [syn::Item]) {
	let mut bindings = BTreeMap::new();
	let mut blocked = BTreeSet::new();
	for item in items.iter() {
		let ident = match item {
			syn::Item::Use(item) => {
				for leaf in leaves(&item.tree) {
					if leaf.glob {
						return;
					}
					let Some(name) = leaf.alias.as_ref().or(leaf.path.last()) else {
						continue;
					};
					let key = name.to_string();
					if item.attrs.is_empty()
						&& item.leading_colon.is_none()
						&& leaf.path.len() >= 2
						&& leaf
							.path
							.first()
							.is_some_and(|root| root == "std" || root == "core")
						&& name != "std" && name != "core"
						&& !bindings.contains_key(&key)
					{
						bindings.insert(key, leaf.path);
					} else {
						blocked.insert(key);
					}
				}
				continue;
			}
			syn::Item::Mod(item) => &item.ident,
			syn::Item::Struct(item) => &item.ident,
			syn::Item::Enum(item) => &item.ident,
			syn::Item::Type(item) => &item.ident,
			syn::Item::Trait(item) => &item.ident,
			syn::Item::TraitAlias(item) => &item.ident,
			syn::Item::Union(item) => &item.ident,
			syn::Item::ExternCrate(item) => {
				item.rename.as_ref().map_or(&item.ident, |(_, name)| name)
			}
			_ => continue,
		};
		blocked.insert(ident.to_string());
	}
	bindings.retain(|name, path| {
		!blocked.contains(name)
			&& path
				.first()
				.is_some_and(|root| !blocked.contains(&root.to_string()))
	});
	if bindings.is_empty() {
		return;
	}

	for item in items {
		let mut normalizer = TypePaths {
			bindings: &bindings,
			shadowed: BTreeSet::new(),
		};
		normalizer.visit_item_mut(item);
	}
}

struct TypePaths<'a> {
	bindings: &'a BTreeMap<String, Vec<syn::Ident>>,
	shadowed: BTreeSet<String>,
}

impl syn::visit_mut::VisitMut for TypePaths<'_> {
	fn visit_item_mod_mut(&mut self, _: &mut syn::ItemMod) {}

	fn visit_block_mut(&mut self, _: &mut syn::Block) {}

	fn visit_expr_mut(&mut self, _: &mut syn::Expr) {}

	fn visit_generics_mut(&mut self, generics: &mut syn::Generics) {
		self.shadowed
			.extend(generics.type_params().map(|ty| ty.ident.to_string()));
		syn::visit_mut::visit_generics_mut(self, generics);
	}

	fn visit_type_path_mut(&mut self, ty: &mut syn::TypePath) {
		syn::visit_mut::visit_type_path_mut(self, ty);
		let path = &mut ty.path;
		if ty.qself.is_none()
			&& path.leading_colon.is_none()
			&& let Some(first) = path.segments.first()
			&& first.arguments.is_none()
			&& let Some(prefix) = self.bindings.get(&first.ident.to_string())
			&& !self.shadowed.contains(&first.ident.to_string())
			&& !prefix
				.iter()
				.any(|name| self.shadowed.contains(&name.to_string()))
		{
			let rest = std::mem::take(&mut path.segments).into_iter().skip(1);
			path.segments = prefix
				.iter()
				.cloned()
				.map(syn::PathSegment::from)
				.chain(rest)
				.collect();
		}
	}
}
