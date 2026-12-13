use quote::ToTokens;
use syn::ItemFn;
use syn::ReturnType;

use super::*;

fn server_attribute(function: &ItemFn) -> &syn::Attribute {
	function
		.attrs
		.iter()
		.find(|attr| attr.path().is_ident("server"))
		.expect("the test function has a server attribute")
}

#[test]
fn reads_the_endpoint_and_json_codecs() {
	let function: ItemFn = syn::parse_quote! {
		#[server(endpoint = "get_repo", input = Json, output = Json)]
		async fn get_repo(full_name: String) -> Result<Option<String>, server_fn::ServerFnError> {
			Ok(None)
		}
	};

	let (prefix, endpoint, protocol) = server_path(server_attribute(&function), &function)
		.unwrap_or_else(|error| panic!("the server attribute parses: {error}"));

	assert_eq!(prefix, "/api");
	assert_eq!(endpoint, "get_repo");
	assert_eq!(
		protocol.to_string(),
		quote!(
			::leptoskit_rpc::server_fn::Http<
				::leptoskit_rpc::server_fn::codec::Json,
				::leptoskit_rpc::server_fn::codec::Json
		>
		)
		.to_string()
	);
}

#[test]
fn defaults_to_the_post_url_request_and_json_response() {
	let function: ItemFn = syn::parse_quote! {
		#[server(endpoint = "search_book")]
		async fn search_book(query: String) -> Result<Vec<String>, server_fn::ServerFnError> {
			Ok(Vec::new())
		}
	};

	let (prefix, endpoint, protocol) = server_path(server_attribute(&function), &function)
		.unwrap_or_else(|error| panic!("the server attribute parses: {error}"));

	assert_eq!(prefix, "/api");
	assert_eq!(endpoint, "search_book");
	assert_eq!(
		protocol.to_string(),
		quote!(
			::leptoskit_rpc::server_fn::Http<
				::leptoskit_rpc::server_fn::codec::PostUrl,
				::leptoskit_rpc::server_fn::codec::Json
		>
		)
		.to_string()
	);
}

#[test]
fn reads_a_custom_prefix_and_endpoint() {
	let function: ItemFn = syn::parse_quote! {
		#[server(prefix = "/machine", endpoint = "decide")]
		async fn decide() -> Result<(), server_fn::ServerFnError> {
			Ok(())
		}
	};

	let (prefix, endpoint, _) = server_path(server_attribute(&function), &function)
		.unwrap_or_else(|error| panic!("the server attribute parses: {error}"));

	assert_eq!(prefix, "/machine");
	assert_eq!(endpoint, "decide");
}

#[test]
fn extracts_the_ok_type_from_a_result() {
	let output: ReturnType = syn::parse_quote!(-> Result<Vec<String>, Error>);

	assert_eq!(
		ok_type(&output).to_token_stream().to_string(),
		"Vec < String >"
	);
}

#[test]
fn leaves_a_non_result_return_type_alone() {
	let output: ReturnType = syn::parse_quote!(-> String);

	assert_eq!(ok_type(&output).to_token_stream().to_string(), "String");
}

#[test]
fn maps_codec_paths_and_strings() {
	let path: syn::Expr = syn::parse_quote!(Json);
	let string: syn::Expr = syn::parse_quote!("GetUrl");

	assert_eq!(
		codec(&path).expect("a path codec").to_string(),
		quote!(::leptoskit_rpc::server_fn::codec::Json).to_string()
	);
	assert_eq!(
		codec(&string).expect("a string codec").to_string(),
		quote!(::leptoskit_rpc::server_fn::codec::GetUrl).to_string()
	);
}

#[test]
fn expands_a_server_function_with_the_metadata_impl() {
	let function: ItemFn = syn::parse_quote! {
		#[server(endpoint = "get_repo", input = Json, output = Json)]
		async fn get_repo(full_name: String) -> Result<Option<String>, server_fn::ServerFnError> {
			Ok(None)
		}
	};

	let expanded = expand(&quote!(crate = "leptoskit_rpc"), &function)
		.unwrap_or_else(|error| panic!("the function expands: {error}"))
		.to_string();

	assert!(expanded.contains("impl :: leptoskit_rpc :: server_fn :: ServerFn for GetRepo"));
	assert!(expanded.contains("const PATH : & 'static str = \"/api/get_repo\""));
}

#[test]
fn reads_an_output_override_and_forwards_the_rest() {
	let function: ItemFn = syn::parse_quote! {
		#[server(endpoint = "feedback_sdk_session", input = Json, output = Json)]
		async fn feedback_sdk_session() -> Answer {
			unreachable!()
		}
	};

	let expanded = expand(
		&quote!(
			crate = "leptoskit_rpc",
			tag = "feedback-sdk",
			output = Value
		),
		&function,
	)
	.unwrap_or_else(|error| panic!("the function expands: {error}"))
	.to_string();

	assert!(expanded.contains("type Output = Value"));
	assert!(!expanded.contains("output = Value"));
}
