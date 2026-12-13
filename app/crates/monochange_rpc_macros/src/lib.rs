//! Publishes the app's Leptos `#[server]` functions to `leptoskit_rpc` 0.5.
//!
//! leptoskit 0.5 replaced its re-export of `leptos::server_fn::ServerFn` with
//! its own `ServerFn` trait. The app's screens and RPCs still use Leptos 0.9's
//! server functions, so this adapter adds the metadata impl `leptoskit_rpc`'s
//! `#[api]` registration reads: the path, the successful output type, the JSON
//! error encoder, and the request codec the `#[server]` attribute names.
//! It does not change the function, its generated client stub, or its error
//! handling.

use heck::ToUpperCamelCase;
use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::ToTokens;
use quote::quote;
use syn::ItemFn;
use syn::Meta;
use syn::MetaNameValue;
use syn::ReturnType;
use syn::Token;
use syn::Type;
use syn::parse::Parser;
use syn::punctuated::Punctuated;

/// Adds the `leptoskit_rpc::server_fn::ServerFn` metadata impl beside a
/// Leptos `#[server]` function and forwards the arguments to `#[api]`.
#[proc_macro_attribute]
pub fn api(args: TokenStream, item: TokenStream) -> TokenStream {
	let args = TokenStream2::from(args);
	let function = syn::parse_macro_input!(item as ItemFn);

	match expand(&args, &function) {
		Ok(tokens) => tokens.into(),
		Err(error) => error.to_compile_error().into(),
	}
}

fn expand(args: &TokenStream2, function: &ItemFn) -> syn::Result<TokenStream2> {
	let server = function
		.attrs
		.iter()
		.find(|attr| attr.path().is_ident("server"))
		.ok_or_else(|| {
			syn::Error::new_spanned(
				&function.sig.ident,
				"`monochange_rpc_macros::api` must sit above a Leptos `#[server]` function",
			)
		})?;
	let (prefix, endpoint, protocol) = server_path(server, function)?;
	let (api_args, output_override) = split_api_args(args)?;
	let struct_ident = syn::Ident::new(
		&function
			.sig
			.ident
			.to_string()
			.trim_start_matches("r#")
			.to_upper_camel_case(),
		function.sig.ident.span(),
	);
	let output = output_override.unwrap_or_else(|| ok_type(&function.sig.output));
	let path = if prefix.is_empty() || prefix == "/" {
		format!("/{}", endpoint.trim_start_matches('/'))
	} else {
		format!(
			"{}/{}",
			prefix.trim_end_matches('/'),
			endpoint.trim_start_matches('/')
		)
	};
	let path = syn::LitStr::new(&path, function.sig.ident.span());

	Ok(quote! {
		#[::leptoskit_rpc::api(#api_args)]
		#function

		#[cfg(not(target_arch = "wasm32"))]
		impl ::leptoskit_rpc::server_fn::ServerFn for #struct_ident {
			const PATH: &'static str = #path;
			type Output = #output;
			type Error = ::leptoskit_rpc::server_fn::ServerFnError;
			type Protocol = #protocol;
		}
	})
}

/// Splits the adapter's `output` override from the arguments forwarded to
/// `#[api]`.
fn split_api_args(args: &TokenStream2) -> syn::Result<(TokenStream2, Option<Type>)> {
	let metas = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(args.clone())?;
	let mut forwarded = Punctuated::<Meta, Token![,]>::new();
	let mut output = None;

	for meta in metas {
		if let Meta::NameValue(value) = &meta
			&& value.path.is_ident("output")
		{
			output = Some(syn::parse2(value.value.to_token_stream())?);
		} else {
			forwarded.push(meta);
		}
	}

	Ok((quote!(#forwarded), output))
}

/// Reads the endpoint path and codecs from the `#[server]` attribute,
/// defaulting the prefix to Leptos's `/api`, the request to `PostUrl`, and the
/// response to `Json`.
fn server_path(
	attr: &syn::Attribute,
	function: &ItemFn,
) -> syn::Result<(String, String, TokenStream2)> {
	let mut prefix = "/api".to_owned();
	let mut endpoint = function
		.sig
		.ident
		.to_string()
		.trim_start_matches("r#")
		.to_owned();
	let mut input = quote!(::leptoskit_rpc::server_fn::codec::PostUrl);
	let mut output = quote!(::leptoskit_rpc::server_fn::codec::Json);

	if let syn::Meta::List(list) = &attr.meta {
		let args =
			Punctuated::<MetaNameValue, Token![,]>::parse_terminated.parse2(list.tokens.clone())?;

		for arg in args {
			if arg.path.is_ident("prefix")
				&& let syn::Expr::Lit(syn::ExprLit {
					lit: syn::Lit::Str(value),
					..
				}) = &arg.value
			{
				prefix = value.value();
			} else if arg.path.is_ident("endpoint")
				&& let syn::Expr::Lit(syn::ExprLit {
					lit: syn::Lit::Str(value),
					..
				}) = &arg.value
			{
				endpoint = value.value();
			}

			if arg.path.is_ident("input")
				&& let Some(codec) = codec(&arg.value)
			{
				input = codec;
			}
			if arg.path.is_ident("output")
				&& let Some(codec) = codec(&arg.value)
			{
				output = codec;
			}
		}
	}

	Ok((
		prefix,
		endpoint,
		quote!(::leptoskit_rpc::server_fn::Http<#input, #output>),
	))
}

/// The `leptoskit_rpc` codec named by a `#[server]` input or output argument.
fn codec(value: &syn::Expr) -> Option<TokenStream2> {
	let ident = match value {
		syn::Expr::Path(path) => path.path.segments.last()?.ident.clone(),
		syn::Expr::Lit(syn::ExprLit {
			lit: syn::Lit::Str(value),
			..
		}) => syn::Ident::new(&value.value(), value.span()),
		_ => return None,
	};

	Some(quote!(::leptoskit_rpc::server_fn::codec::#ident))
}

/// The `Ok` type of a `Result`, or the return type itself when it is not a
/// `Result`.
fn ok_type(output: &ReturnType) -> Type {
	if let ReturnType::Type(_, ty) = output
		&& let Type::Path(path) = ty.as_ref()
		&& let Some(segment) = path.path.segments.last()
		&& segment.ident == "Result"
		&& let syn::PathArguments::AngleBracketed(args) = &segment.arguments
		&& let Some(syn::GenericArgument::Type(ok)) = args.args.first()
	{
		return ok.clone();
	}

	match output {
		ReturnType::Type(_, ty) => (**ty).clone(),
		ReturnType::Default => syn::parse_quote!(()),
	}
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
