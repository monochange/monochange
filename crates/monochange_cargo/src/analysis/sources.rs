use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;

use monochange_core::PackageSnapshotFile;
use syn::visit_mut::VisitMut;

use super::PublicSymbol;
use super::collect_public_symbols;
use super::is_public;

/// Rust sources an analyzer already parsed, keyed by path and exact contents.
///
/// One classification compares the same candidate with its base, its source
/// commit, and every matching release, so most files come back unchanged in
/// later comparisons. Parsing dominates that work, and the result depends on
/// nothing but the path and the text.
#[derive(Debug, Default)]
pub(super) struct SourceCache {
	files: Mutex<HashMap<PathBuf, HashMap<String, Arc<ParsedSource>>>>,
}

#[derive(Debug, Default)]
struct ParsedSource {
	symbols: OnceLock<Result<Vec<Arc<PublicSymbol>>, String>>,
	references: OnceLock<Option<Arc<SourceReferences>>>,
}

impl SourceCache {
	/// Return the public symbols the file declares, or its parse error.
	pub(super) fn symbols(
		&self,
		file: &PackageSnapshotFile,
	) -> Result<Vec<Arc<PublicSymbol>>, String> {
		self.parsed(file)
			.symbols
			.get_or_init(|| {
				collect_public_symbols(file)
					.map(|symbols| symbols.into_iter().map(Arc::new).collect())
			})
			.clone()
	}

	/// Return what the file refers to by name, or `None` when it does not parse.
	pub(super) fn references(&self, file: &PackageSnapshotFile) -> Option<Arc<SourceReferences>> {
		self.parsed(file)
			.references
			.get_or_init(|| {
				syn::parse_file(&file.contents)
					.ok()
					.map(|parsed| Arc::new(SourceReferences::collect(parsed)))
			})
			.clone()
	}

	/// The lock covers only the lookup, so workers parse different files at once.
	fn parsed(&self, file: &PackageSnapshotFile) -> Arc<ParsedSource> {
		let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
		let versions = files.entry(file.path.clone()).or_default();

		if let Some(parsed) = versions.get(&file.contents) {
			return Arc::clone(parsed);
		}

		let parsed = Arc::new(ParsedSource::default());
		versions.insert(file.contents.clone(), Arc::clone(&parsed));
		parsed
	}
}

/// Names a source file mentions in places that can expose a module.
#[derive(Debug, Default)]
pub(super) struct SourceReferences {
	/// Private modules declared at the top level with their body in another file.
	pub(super) private_modules: Vec<PrivateModule>,
	/// Everything the rest of the file mentions.
	pub(super) mentions: Mentions,
}

/// A private `mod name;` declaration and the names it mentions, its own included.
#[derive(Debug)]
pub(super) struct PrivateModule {
	pub(super) name: String,
	pub(super) mentions: Mentions,
}

/// Identifiers and `path` attributes found outside function bodies.
#[derive(Debug, Default)]
pub(super) struct Mentions {
	identifiers: HashSet<String>,
	path_attributes: BTreeSet<String>,
	/// Invocations in item position may synthesize re-exports of any module.
	has_item_macro: bool,
}

impl SourceReferences {
	fn collect(mut file: syn::File) -> Self {
		let mut references = Self::default();
		file.items.retain_mut(|item| {
			let Some(name) = private_module_name(item) else {
				return true;
			};
			let mut mentions = Mentions::default();
			mentions.visit_item_mut(item);
			references
				.private_modules
				.push(PrivateModule { name, mentions });
			false
		});
		references.mentions.visit_file_mut(&mut file);
		references
	}

	/// Whether any part of the file, private module declarations included, can
	/// expose the module called `name`.
	pub(super) fn mention(&self, name: &str) -> bool {
		self.mentions.contain(name)
			|| self
				.private_modules
				.iter()
				.any(|module| module.mentions.contain(name))
	}
}

impl Mentions {
	pub(super) fn contain(&self, name: &str) -> bool {
		self.has_item_macro
			|| self.identifiers.contains(name)
			|| (!self.path_attributes.is_empty() && {
				let file_name = format!("{name}.rs");
				self.path_attributes
					.iter()
					.any(|attribute| attribute.contains(&file_name))
			})
	}
}

/// Return the name of a direct, ordinary, private, out-of-line module.
fn private_module_name(item: &syn::Item) -> Option<String> {
	let syn::Item::Mod(module) = item else {
		return None;
	};
	let is_ordinary = module.content.is_none()
		&& !is_public(&module.vis)
		&& module
			.attrs
			.iter()
			.all(|attr| attr.path().is_ident("cfg") || attr.path().is_ident("doc"));

	is_ordinary.then(|| module.ident.to_string())
}

impl VisitMut for Mentions {
	fn visit_ident_mut(&mut self, ident: &mut syn::Ident) {
		self.identifiers.insert(ident.to_string());
	}

	fn visit_attribute_mut(&mut self, attr: &mut syn::Attribute) {
		if attr.path().is_ident("path") || attr.path().is_ident("cfg_attr") {
			self.path_attributes.insert(super::render_signature(attr));
		}
	}

	// A call in a function body does not export the called module. An
	// import, alias, return type, or other declaration can expose its items.
	fn visit_block_mut(&mut self, _: &mut syn::Block) {}

	fn visit_item_macro_mut(&mut self, _: &mut syn::ItemMacro) {
		self.has_item_macro = true;
	}
}

#[cfg(test)]
#[path = "__tests__/sources_tests.rs"]
mod tests;
