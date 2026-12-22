use std::collections::BTreeSet;
use std::io::BufRead;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use monochange_config::validate_workspace;
use monochange_core::CliCommandDefinition;
use monochange_core::ReleaseManifest;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

use crate::ChangeBump;
use crate::PreparedRelease;

const DEFAULT_PROTOCOL_VERSION: &str = "2025-03-26";
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];
const JSON_RPC_PARSE_ERROR: i64 = -32700;
const JSON_RPC_INVALID_REQUEST: i64 = -32600;
const JSON_RPC_METHOD_NOT_FOUND: i64 = -32601;
const JSON_RPC_INVALID_PARAMS: i64 = -32602;
const JSON_RPC_INTERNAL_ERROR: i64 = -32603;

/// Wrapper matching the MCP parameter signature used by tool handlers.
#[derive(Debug)]
pub(crate) struct Parameters<T>(pub T);

/// Structured error returned by MCP JSON-RPC handlers.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct McpError {
	pub code: i64,
	pub message: String,
}

impl McpError {
	fn invalid_params(message: impl Into<String>) -> Self {
		Self {
			code: JSON_RPC_INVALID_PARAMS,
			message: message.into(),
		}
	}

	fn internal_error(message: impl Into<String>) -> Self {
		Self {
			code: JSON_RPC_INTERNAL_ERROR,
			message: message.into(),
		}
	}
}

impl std::fmt::Display for McpError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{} (code {})", self.message, self.code)
	}
}

/// Content item returned in an MCP `tools/call` response.
#[derive(Debug, Clone, Serialize, Eq, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum ContentBlock {
	Text { text: String },
}

impl ContentBlock {
	fn text(text: impl Into<String>) -> Self {
		Self::Text { text: text.into() }
	}
}

/// Result returned by an MCP tool invocation.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CallToolResult {
	pub content: Vec<ContentBlock>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub structured_content: Option<Value>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub is_error: Option<bool>,
}

impl CallToolResult {
	fn success(content: Vec<ContentBlock>) -> Self {
		Self {
			content,
			structured_content: None,
			is_error: Some(false),
		}
	}

	fn error(content: Vec<ContentBlock>) -> Self {
		Self {
			content,
			structured_content: None,
			is_error: Some(true),
		}
	}
}

/// Server capability descriptor returned during MCP initialization.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ServerCapabilities {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub tools: Option<Value>,
}

/// Server metadata returned during MCP initialization.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ServerConfig {
	pub capabilities: ServerCapabilities,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub instructions: Option<String>,
}

/// Tool descriptor returned by MCP `tools/list`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolDescriptor {
	pub name: &'static str,
	pub description: &'static str,
	pub input_schema: Value,
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
	#[serde(default)]
	id: Option<Value>,
	method: String,
	#[serde(default)]
	params: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitializeParams {
	#[serde(default)]
	protocol_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CallToolParams {
	name: String,
	#[serde(default)]
	arguments: Option<Value>,
}

/// Common `path` parameter used by MCP tools that operate on a repository root.
#[derive(Debug, Default, Deserialize)]
pub struct PathParam {
	pub path: Option<String>,
}

/// Empty payload for tools that do not need arguments.
#[derive(Debug, Default, Deserialize)]
pub struct EmptyParam {}

/// Input payload for the MCP changeset diagnostics tool.
#[derive(Debug, Default, Deserialize)]
pub struct DiagnosticsParam {
	pub path: Option<String>,
	#[serde(default)]
	pub changeset: Vec<String>,
}

/// Input payload for the MCP lint explanation tool.
#[derive(Debug, Deserialize)]
pub struct LintExplainParam {
	pub id: String,
}

/// Input payload for the MCP change-file creation tool.
#[derive(Debug, Deserialize)]
pub struct ChangeParam {
	pub path: Option<String>,
	pub package: Vec<String>,
	pub bump: McpChangeBump,
	pub version: Option<String>,
	pub reason: String,
	#[serde(rename = "type")]
	pub change_type: Option<String>,
	#[serde(default)]
	pub caused_by: Vec<String>,
	pub details: Option<String>,
	pub output: Option<String>,
}

/// Input payload for the MCP changeset-policy evaluation tool.
#[derive(Debug, Deserialize)]
pub struct AffectedParam {
	pub path: Option<String>,
	pub changed_paths: Vec<String>,
	#[serde(default)]
	pub labels: Vec<String>,
}

/// Input payload for the MCP analyze-changes tool.
#[derive(Debug, Default, Deserialize)]
pub struct AnalyzeChangesParam {
	pub path: Option<String>,
	/// Explicit frame specification (e.g., "working", "main...feature", "pr:target,source")
	pub frame: Option<String>,
	/// Detection level: "basic", "signature", or "semantic"
	pub detection_level: Option<String>,
	/// Maximum number of changeset suggestions to generate
	pub max_suggestions: Option<usize>,
}

/// Input payload for the MCP API change classification tool.
#[derive(Debug, Default, Deserialize)]
pub struct ClassifyChangesParam {
	pub path: Option<String>,
	/// Base git ref. Defaults to the repository's remote default branch.
	pub base: Option<String>,
	/// Head git ref. Defaults to `HEAD`.
	pub head: Option<String>,
	/// Release git ref override. By default, each release owner uses its latest tag.
	pub release: Option<String>,
	/// Package ids or names to include. An empty list includes every affected package.
	#[serde(default)]
	pub packages: Vec<String>,
	/// Detection level: `basic`, `signature`, or `semantic`.
	pub detection_level: Option<String>,
	/// Include packages with no findings in the report.
	#[serde(default)]
	pub include_unchanged: bool,
	/// Dependency propagation mode: `none` or `public`.
	pub dependency_propagation: Option<String>,
}

/// Input payload for the MCP validate-changeset tool.
#[derive(Debug, Deserialize)]
pub struct ValidateChangesetParam {
	pub path: Option<String>,
	/// Path to the changeset file to validate
	pub changeset_path: String,
}

/// Validation issue for a changeset.
#[derive(Debug, Serialize)]
#[non_exhaustive]
pub struct ValidationIssue {
	pub severity: String,
	pub message: String,
	pub suggestion: Option<String>,
}

/// Parse a frame string into a `ChangeFrame`.
fn parse_frame(frame_str: &str) -> monochange_analysis::ChangeFrame {
	use monochange_analysis::ChangeFrame;

	if frame_str == "working" || frame_str == "HEAD" {
		return ChangeFrame::WorkingDirectory;
	}

	if frame_str == "staged" {
		return ChangeFrame::StagedOnly;
	}

	// Try parsing as branch range: "main...feature"
	if let Some((base, head)) = frame_str.split_once("...") {
		return ChangeFrame::BranchRange {
			base: base.to_string(),
			head: head.to_string(),
		};
	}

	// Try parsing as PR format: "pr:target,source"
	if let Some(stripped) = frame_str.strip_prefix("pr:")
		&& let Some((target, pr_branch)) = stripped.split_once(',')
	{
		return ChangeFrame::PullRequest {
			target: target.to_string(),
			pr_branch: pr_branch.to_string(),
		};
	}

	// Default to working directory
	ChangeFrame::WorkingDirectory
}

/// Parse a detection level string.
fn parse_detection_level(level: &str) -> monochange_analysis::DetectionLevel {
	use monochange_analysis::DetectionLevel;

	match level.to_lowercase().as_str() {
		"basic" => DetectionLevel::Basic,
		"semantic" => DetectionLevel::Semantic,
		_ => DetectionLevel::Signature, // Default
	}
}

/// Validate changeset content against semantic diff output.
fn validate_changeset_content(
	changeset: &monochange_config::LoadedChangesetFile,
	analysis: &monochange_analysis::ChangeAnalysis,
) -> Vec<ValidationIssue> {
	let mut issues = Vec::new();
	let changeset_text = render_changeset_text(changeset);
	let mentioned_refs = extract_backticked_refs(&changeset_text);
	let mut known_item_refs = BTreeSet::new();
	let mut known_package_refs = BTreeSet::new();
	let mut targeted_package_ids = BTreeSet::new();

	for signal in &changeset.signals {
		targeted_package_ids.insert(signal.package_id.clone());
	}

	for package_id in &targeted_package_ids {
		let Some(package_analysis) = find_package_analysis(analysis, package_id) else {
			issues.push(ValidationIssue {
				severity: "error".to_string(),
				message: format!(
					"changeset targets `{package_id}` but that package has no current diff in the analyzed frame"
				),
				suggestion: Some(
					"remove the stale target, update the changeset to match the current diff, or analyze a different frame".to_string(),
				),
			});
			continue;
		};
		let package_label = &package_analysis.package_id;

		known_package_refs.insert(package_analysis.package_id.clone());
		known_package_refs.insert(package_analysis.package_name.clone());
		known_package_refs.insert(package_analysis.package_record_id.clone());

		let item_refs = semantic_item_refs(package_analysis);
		known_item_refs.extend(item_refs.iter().cloned());

		if package_analysis.semantic_changes.is_empty() {
			issues.push(ValidationIssue {
				severity: "warning".to_string(),
				message: format!(
					"changeset targets `{package_label}` but no semantic changes were detected for that package"
				),
				suggestion: Some(
					"if the change is intentionally internal, review it manually; otherwise update the changeset or the analyzed frame".to_string(),
				),
			});
			continue;
		}

		let mentions_detected_item = mentioned_refs
			.iter()
			.any(|reference| item_refs.contains(reference));

		if !mentioned_refs.is_empty() && mentions_detected_item {
			continue;
		}

		debug_assert!(
			!item_refs.is_empty(),
			"semantic changes should yield at least one item reference"
		);
		let examples = render_semantic_item_examples(item_refs.iter());

		issues.push(ValidationIssue {
			severity: "warning".to_string(),
			message: format!(
				"changeset does not mention any detected semantic item for `{package_label}`"
			),
			suggestion: Some(format!(
				"mention one or more changed items such as {examples}"
			)),
		});
	}

	for reference in mentioned_refs {
		if known_item_refs.contains(&reference) || known_package_refs.contains(&reference) {
			continue;
		}

		issues.push(ValidationIssue {
			severity: "error".to_string(),
			message: format!(
				"changeset references `{reference}` but that item was not found in the current semantic diff"
			),
			suggestion: Some(
				"remove the stale reference or update it to match the current code change"
					.to_string(),
			),
		});
	}

	issues
}

fn find_package_analysis<'a>(
	analysis: &'a monochange_analysis::ChangeAnalysis,
	package_id: &str,
) -> Option<&'a monochange_analysis::PackageChangeAnalysis> {
	analysis
		.package_analyses
		.values()
		.find(|package| package.package_id == package_id || package.package_record_id == package_id)
}

fn render_changeset_text(changeset: &monochange_config::LoadedChangesetFile) -> String {
	let mut text = String::new();
	let mut wrote_part = false;

	if let Some(summary) = &changeset.summary {
		text.push_str(summary);
		wrote_part = true;
	}

	if let Some(details) = &changeset.details {
		if wrote_part {
			text.push_str("\n\n");
		}

		text.push_str(details);
	}

	text
}

fn render_semantic_item_examples<'a>(items: impl IntoIterator<Item = &'a String>) -> String {
	let mut rendered = String::new();

	for (index, item) in items.into_iter().take(3).enumerate() {
		if index > 0 {
			rendered.push_str(", ");
		}

		rendered.push('`');
		rendered.push_str(item);
		rendered.push('`');
	}

	rendered
}

fn extract_backticked_refs(text: &str) -> BTreeSet<String> {
	let mut refs = BTreeSet::new();
	let mut current = String::new();
	let mut inside = false;

	for character in text.chars() {
		if character == '`' {
			if inside && !current.trim().is_empty() {
				refs.insert(current.trim().to_string());
			}

			inside = !inside;
			current.clear();
			continue;
		}

		if inside {
			current.push(character);
		}
	}

	refs
}

fn semantic_item_refs(
	package_analysis: &monochange_analysis::PackageChangeAnalysis,
) -> BTreeSet<String> {
	let mut refs = BTreeSet::new();

	for change in &package_analysis.semantic_changes {
		refs.insert(change.item_path.clone());

		if let Some(last_segment) = change.item_path.rsplit("::").next() {
			refs.insert(last_segment.to_string());
		}
	}

	refs
}

/// Semver bump accepted by the MCP change-file tool.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpChangeBump {
	None,
	Patch,
	Minor,
	Major,
}

impl From<McpChangeBump> for ChangeBump {
	fn from(value: McpChangeBump) -> Self {
		match value {
			McpChangeBump::None => Self::None,
			McpChangeBump::Patch => Self::Patch,
			McpChangeBump::Minor => Self::Minor,
			McpChangeBump::Major => Self::Major,
		}
	}
}

/// Stdio MCP server exposing structured `monochange` tools.
#[derive(Debug, Clone, Default)]
pub struct MonochangeMcpServer;

fn resolve_root(path: Option<&str>) -> PathBuf {
	resolve_root_with_current_dir(path, std::env::current_dir)
}

fn resolve_root_with_current_dir(
	path: Option<&str>,
	current_dir: impl FnOnce() -> std::io::Result<PathBuf>,
) -> PathBuf {
	let Some(path_str) = path else {
		return current_dir().unwrap_or_else(|_| PathBuf::from("."));
	};

	PathBuf::from(path_str)
}

fn json_result(value: Value) -> CallToolResult {
	let text = serde_json::to_string_pretty(&value)
		.unwrap_or_else(|_| "{\"ok\":false,\"summary\":\"failed to serialize\"}".to_string());
	let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
	result.structured_content = Some(value);
	result
}

fn json_error_result(value: Value) -> CallToolResult {
	let text = serde_json::to_string_pretty(&value)
		.unwrap_or_else(|_| "{\"ok\":false,\"summary\":\"failed to serialize\"}".to_string());
	let mut result = CallToolResult::error(vec![ContentBlock::text(text)]);
	result.structured_content = Some(value);
	result
}

fn manifest_for_prepared_release(prepared_release: &PreparedRelease) -> ReleaseManifest {
	let cli_command = CliCommandDefinition {
		name: "release-manifest".to_string(),
		help_text: Some("Render a release manifest for MCP consumers".to_string()),
		inputs: Vec::new(),
		steps: Vec::new(),
		dry_run: false,
	};
	super::build_release_manifest(&cli_command, prepared_release, None)
}

fn prepared_release_value(prepared_release: &PreparedRelease) -> Value {
	json!({
		"dry_run": prepared_release.dry_run,
		"version": prepared_release.version,
		"group_version": prepared_release.group_version,
		"released_packages": prepared_release.released_packages,
		"release_targets": prepared_release.release_targets,
		"changed_files": prepared_release.changed_files,
		"updated_changelogs": prepared_release.updated_changelogs,
		"deleted_changesets": prepared_release.deleted_changesets,
		"changesets": prepared_release.changesets,
		"plan": prepared_release.plan,
	})
}

fn path_schema() -> Value {
	json!({
		"type": "object",
		"properties": {
			"path": { "type": ["string", "null"] }
		}
	})
}

fn parse_tool_arguments<T: for<'de> Deserialize<'de>>(
	arguments: Option<Value>,
) -> Result<T, McpError> {
	let raw = arguments.unwrap_or_else(|| json!({}));
	serde_json::from_value(raw)
		.map_err(|error| McpError::invalid_params(format!("invalid tool arguments: {error}")))
}

fn negotiate_protocol_version(requested: Option<&str>) -> String {
	match requested {
		Some(version) if SUPPORTED_PROTOCOL_VERSIONS.contains(&version) => version.to_string(),
		_ => DEFAULT_PROTOCOL_VERSION.to_string(),
	}
}

fn json_rpc_result(id: &Value, result: &Value) -> Value {
	json!({
		"jsonrpc": "2.0",
		"id": id,
		"result": result,
	})
}

fn json_rpc_error(id: &Value, code: i64, message: impl Into<String>) -> Value {
	json!({
		"jsonrpc": "2.0",
		"id": id,
		"error": {
			"code": code,
			"message": message.into(),
		},
	})
}

#[allow(clippy::unused_self, clippy::unnecessary_wraps)]
impl MonochangeMcpServer {
	/// Construct a server with the default tool registry.
	pub fn new() -> Self {
		Self
	}

	pub(crate) fn get_info(&self) -> ServerConfig {
		ServerConfig {
			capabilities: ServerCapabilities {
				tools: Some(json!({})),
			},
			instructions: Some(
				"monochange manages versions, manifest linting, change classification, and releases \
				 across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, \
				 and GitHub Actions workspaces. All tools except monochange_change are read-only or \
				 dry-run. Read monochange.toml (and .monochange/overrides.toml if present) first, \
				 inspect packages with monochange_discover, classify changes with \
				 monochange_classify_changes (note: MCP sets skip_cli_snapshots=true; use `monochange \
				 change classify` over the CLI when packages register CLI snapshot emitters), author \
				 explicit .changeset files with monochange_change, validate with \
				 monochange_validate_changeset and monochange_validate, and preview with \
				 monochange_release_preview or monochange_release_manifest. Run `monochange skill read \
				 mcp` for full offline agent guidance."
					.into(),
			),
		}
	}

	pub(crate) fn list_tools(&self) -> Vec<ToolDescriptor> {
		vec![
			ToolDescriptor {
				name: "monochange_validate",
				description: "Validate monochange.toml and .changeset targets for a repository.",
				input_schema: path_schema(),
			},
			ToolDescriptor {
				name: "monochange_discover",
				description: "Discover packages, dependencies, and groups across the repository.",
				input_schema: path_schema(),
			},
			ToolDescriptor {
				name: "monochange_diagnostics",
				description: "Inspect pending changesets with git and review context as structured JSON.",
				input_schema: json!({
					"type": "object",
					"properties": {
						"path": { "type": ["string", "null"] },
						"changeset": {
							"type": "array",
							"items": { "type": "string" }
						}
					}
				}),
			},
			ToolDescriptor {
				name: "monochange_change",
				description: "Write a .changeset markdown file for one or more package or group ids.",
				input_schema: json!({
					"type": "object",
					"required": ["package", "bump", "reason"],
					"properties": {
						"path": { "type": ["string", "null"] },
						"package": {
							"type": "array",
							"items": { "type": "string" }
						},
						"bump": {
							"type": "string",
							"enum": ["none", "patch", "minor", "major"]
						},
						"version": { "type": ["string", "null"] },
						"reason": { "type": "string" },
						"type": { "type": ["string", "null"] },
						"caused_by": {
							"type": "array",
							"items": { "type": "string" }
						},
						"details": { "type": ["string", "null"] },
						"output": { "type": ["string", "null"] }
					}
				}),
			},
			ToolDescriptor {
				name: "monochange_release_preview",
				description: "Prepare a dry-run release preview from discovered .changeset files.",
				input_schema: path_schema(),
			},
			ToolDescriptor {
				name: "monochange_release_manifest",
				description: "Generate a dry-run release manifest JSON document for downstream automation.",
				input_schema: path_schema(),
			},
			ToolDescriptor {
				name: "monochange_affected_packages",
				description: "Evaluate changeset policy from changed paths and optional labels.",
				input_schema: json!({
					"type": "object",
					"required": ["changed_paths"],
					"properties": {
						"path": { "type": ["string", "null"] },
						"changed_paths": {
							"type": "array",
							"items": { "type": "string" }
						},
						"labels": {
							"type": "array",
							"items": { "type": "string" }
						}
					}
				}),
			},
			ToolDescriptor {
				name: "monochange_lint_catalog",
				description: "List registered manifest lint rules and presets as structured JSON.",
				input_schema: json!({
					"type": "object",
					"properties": {}
				}),
			},
			ToolDescriptor {
				name: "monochange_lint_explain",
				description: "Explain one manifest lint rule or preset as structured JSON.",
				input_schema: json!({
					"type": "object",
					"required": ["id"],
					"properties": {
						"id": { "type": "string" }
					}
				}),
			},
			ToolDescriptor {
				name: "monochange_analyze_changes",
				description: "Analyze git diff and return ecosystem-specific semantic diffs for changed packages.",
				input_schema: json!({
					"type": "object",
					"properties": {
						"path": { "type": ["string", "null"] },
						"frame": { "type": ["string", "null"] },
						"detection_level": { "type": ["string", "null"] },
						"max_suggestions": { "type": ["integer", "null"], "minimum": 0 }
					}
				}),
			},
			ToolDescriptor {
				name: "monochange_classify_changes",
				description: "Compare the pull-request candidate with the default branch and latest release, then return evidence-backed package bump recommendations.",
				input_schema: json!({
					"type": "object",
					"properties": {
						"path": { "type": ["string", "null"] },
						"base": { "type": ["string", "null"] },
						"head": { "type": ["string", "null"] },
						"release": { "type": ["string", "null"] },
						"packages": {
							"type": "array",
							"items": { "type": "string" }
						},
						"detection_level": { "type": ["string", "null"] },
						"include_unchanged": { "type": "boolean" },
						"dependency_propagation": { "type": ["string", "null"] }
					}
				}),
			},
			ToolDescriptor {
				name: "monochange_validate_changeset",
				description: "Validate that a changeset matches the current semantic diff for its targeted packages.",
				input_schema: json!({
					"type": "object",
					"required": ["changeset_path"],
					"properties": {
						"path": { "type": ["string", "null"] },
						"changeset_path": { "type": "string" }
					}
				}),
			},
		]
	}

	async fn dispatch_tool(
		&self,
		name: &str,
		arguments: Option<Value>,
	) -> Result<CallToolResult, McpError> {
		match name {
			"monochange_validate" => self.validate(Parameters(parse_tool_arguments(arguments)?)),
			"monochange_discover" => self.discover(Parameters(parse_tool_arguments(arguments)?)),
			"monochange_diagnostics" => {
				self.diagnostics(Parameters(parse_tool_arguments(arguments)?))
					.await
			}
			"monochange_change" => self.change(Parameters(parse_tool_arguments(arguments)?)),
			"monochange_release_preview" => {
				self.release_preview(Parameters(parse_tool_arguments(arguments)?))
					.await
			}
			"monochange_release_manifest" => {
				self.release_manifest(Parameters(parse_tool_arguments(arguments)?))
					.await
			}
			"monochange_affected_packages" => {
				self.affected_packages(Parameters(parse_tool_arguments(arguments)?))
					.await
			}
			"monochange_lint_catalog" => {
				self.lint_catalog(Parameters(parse_tool_arguments(arguments)?))
			}
			"monochange_lint_explain" => {
				self.lint_explain(Parameters(parse_tool_arguments(arguments)?))
			}
			"monochange_analyze_changes" => {
				self.analyze_changes(Parameters(parse_tool_arguments(arguments)?))
			}
			"monochange_classify_changes" => {
				self.classify_changes(Parameters(parse_tool_arguments(arguments)?))
			}
			"monochange_validate_changeset" => {
				self.validate_changeset(Parameters(parse_tool_arguments(arguments)?))
			}
			other => Err(McpError::invalid_params(format!("unknown tool `{other}`"))),
		}
	}

	pub(crate) async fn handle_json_rpc_line(&self, line: &str) -> Option<Value> {
		let trimmed = line.trim();
		if trimmed.is_empty() {
			return None;
		}

		let raw_value: Value = match serde_json::from_str(trimmed) {
			Ok(value) => value,
			Err(error) => {
				return Some(json_rpc_error(
					&Value::Null,
					JSON_RPC_PARSE_ERROR,
					format!("parse error: {error}"),
				));
			}
		};

		let fallback_id = raw_value.get("id").cloned();
		let request: JsonRpcRequest = match serde_json::from_value(raw_value) {
			Ok(request) => request,
			Err(error) => {
				let id = fallback_id.unwrap_or(Value::Null);
				return Some(json_rpc_error(
					&id,
					JSON_RPC_INVALID_REQUEST,
					format!("invalid request: {error}"),
				));
			}
		};

		let Some(id) = request.id else {
			// JSON-RPC notifications (e.g. `notifications/initialized`) expect no response.
			return None;
		};

		match request.method.as_str() {
			"initialize" => {
				let requested_version = request
					.params
					.and_then(|value| serde_json::from_value::<InitializeParams>(value).ok())
					.and_then(|params| params.protocol_version);
				let info = self.get_info();
				Some(json_rpc_result(
					&id,
					&json!({
						"protocolVersion": negotiate_protocol_version(requested_version.as_deref()),
						"capabilities": info.capabilities,
						"serverInfo": {
							"name": "monochange",
							"version": env!("CARGO_PKG_VERSION"),
						},
						"instructions": info.instructions,
					}),
				))
			}
			"ping" => Some(json_rpc_result(&id, &json!({}))),
			"tools/list" => {
				Some(json_rpc_result(
					&id,
					&json!({
						"tools": self.list_tools(),
					}),
				))
			}
			"tools/call" => {
				let params: CallToolParams = match request
					.params
					.ok_or_else(|| McpError::invalid_params("missing tools/call params"))
					.and_then(|value| {
						serde_json::from_value(value).map_err(|error| {
							McpError::invalid_params(format!("invalid tools/call params: {error}"))
						})
					}) {
					Ok(params) => params,
					Err(error) => return Some(json_rpc_error(&id, error.code, error.message)),
				};

				match self.dispatch_tool(&params.name, params.arguments).await {
					Ok(result) => {
						match serde_json::to_value(result) {
							Ok(value) => Some(json_rpc_result(&id, &value)),
							Err(error) => {
								Some(json_rpc_error(
									&id,
									JSON_RPC_INTERNAL_ERROR,
									error.to_string(),
								))
							}
						}
					}
					Err(error) => Some(json_rpc_error(&id, error.code, error.message)),
				}
			}
			other => {
				Some(json_rpc_error(
					&id,
					JSON_RPC_METHOD_NOT_FOUND,
					format!("method not found: {other}"),
				))
			}
		}
	}

	pub(crate) async fn serve_io<R: BufRead, W: Write>(
		&self,
		reader: &mut R,
		writer: &mut W,
	) -> std::io::Result<()> {
		let mut line = String::new();
		loop {
			line.clear();
			let bytes_read = reader.read_line(&mut line)?;
			if bytes_read == 0 {
				break;
			}

			if let Some(response) = self.handle_json_rpc_line(&line).await {
				let encoded = serde_json::to_string(&response)
					.map_err(|error| std::io::Error::other(error.to_string()))?;
				writer.write_all(encoded.as_bytes())?;
				writer.write_all(b"\n")?;
				writer.flush()?;
			}
		}

		Ok(())
	}

	fn validate(
		&self,
		Parameters(params): Parameters<PathParam>,
	) -> Result<CallToolResult, McpError> {
		let root = resolve_root(params.path.as_deref());

		if let Err(error) = validate_workspace(&root) {
			return Ok(json_error_result(json!({
				"ok": false,
				"action": "validate",
				"root": root,
				"summary": error.render(),
				"error": error.render()
			})));
		}

		Ok(json_result(json!({
			"ok": true,
			"action": "validate",
			"root": root,
			"summary": "workspace validation passed"
		})))
	}

	fn discover(
		&self,
		Parameters(params): Parameters<PathParam>,
	) -> Result<CallToolResult, McpError> {
		let root = resolve_root(params.path.as_deref());

		let report = match crate::discover_workspace(&root) {
			Ok(report) => report,
			Err(error) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "discover",
					"root": root,
					"summary": error.render(),
					"error": error.render()
				})));
			}
		};

		Ok(json_result(json!({
			"ok": true,
			"action": "discover",
			"summary": format!(
				"Discovered {} package(s) and {} dependency edge(s).",
				report.packages.len(),
				report.dependencies.len()
			),
			"report": report,
		})))
	}

	async fn diagnostics(
		&self,
		Parameters(params): Parameters<DiagnosticsParam>,
	) -> Result<CallToolResult, McpError> {
		let root = resolve_root(params.path.as_deref());

		let report = match crate::changesets::diagnose_changesets(&root, &params.changeset).await {
			Ok(report) => report,
			Err(error) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "diagnostics",
					"root": root,
					"summary": error.render(),
					"error": error.render()
				})));
			}
		};

		Ok(json_result(json!({
			"ok": true,
			"action": "diagnostics",
			"summary": format!(
				"Loaded {} changeset diagnostic record(s).",
				report.changesets.len()
			),
			"report": report,
		})))
	}

	fn change(
		&self,
		Parameters(params): Parameters<ChangeParam>,
	) -> Result<CallToolResult, McpError> {
		let root = resolve_root(params.path.as_deref());
		let output = params.output.as_deref().map(Path::new);
		let bump = ChangeBump::from(params.bump);

		let request = crate::AddChangeFileRequest::builder()
			.package_refs(&params.package)
			.bump(bump.into())
			.reason(&params.reason)
			.version(params.version.as_deref())
			.change_type(params.change_type.as_deref())
			.caused_by(&params.caused_by)
			.details(params.details.as_deref())
			.output(output)
			.build();

		let paths = match crate::add_change_files(&root, request) {
			Ok(paths) => paths,
			Err(error) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "change",
					"root": root,
					"summary": error.render(),
					"error": error.render()
				})));
			}
		};

		if let [path] = paths.as_slice() {
			return Ok(json_result(json!({
				"ok": true,
				"action": "change",
				"root": root,
				"path": path,
				"summary": format!("Wrote change file {}", path.display())
			})));
		}

		let summary_paths = paths
			.iter()
			.map(|path| path.display().to_string())
			.collect::<Vec<_>>()
			.join(", ");
		Ok(json_result(json!({
			"ok": true,
			"action": "change",
			"root": root,
			"path": paths.first(),
			"paths": paths,
			"summary": format!("Wrote {} change files (split by cohort): {summary_paths}", paths.len())
		})))
	}

	async fn release_preview(
		&self,
		Parameters(params): Parameters<PathParam>,
	) -> Result<CallToolResult, McpError> {
		let root = resolve_root(params.path.as_deref());

		let prepared_release = match crate::prepare_release(&root, true).await {
			Ok(release) => release,
			Err(error) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "release_preview",
					"root": root,
					"summary": error.render(),
					"error": error.render()
				})));
			}
		};

		Ok(json_result(json!({
			"ok": true,
			"action": "release_preview",
			"summary": format!(
				"Prepared dry-run release preview with {} release target(s).",
				prepared_release.release_targets.len()
			),
			"release": prepared_release_value(&prepared_release)
		})))
	}

	async fn release_manifest(
		&self,
		Parameters(params): Parameters<PathParam>,
	) -> Result<CallToolResult, McpError> {
		let root = resolve_root(params.path.as_deref());

		let prepared_release = match crate::prepare_release(&root, true).await {
			Ok(release) => release,
			Err(error) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "release_manifest",
					"root": root,
					"summary": error.render(),
					"error": error.render()
				})));
			}
		};

		let manifest = manifest_for_prepared_release(&prepared_release);

		Ok(json_result(json!({
			"ok": true,
			"action": "release_manifest",
			"summary": format!(
				"Generated dry-run release manifest with {} release target(s).",
				manifest.release_targets.len()
			),
			"manifest": manifest,
		})))
	}

	async fn affected_packages(
		&self,
		Parameters(params): Parameters<AffectedParam>,
	) -> Result<CallToolResult, McpError> {
		let root = resolve_root(params.path.as_deref());

		let evaluation =
			match crate::affected_packages(&root, &params.changed_paths, &params.labels).await {
				Ok(eval) => eval,
				Err(error) => {
					return Ok(json_error_result(json!({
						"ok": false,
						"action": "affected_packages",
						"root": root,
						"summary": error.render(),
						"error": error.render()
					})));
				}
			};

		Ok(json_result(json!({
			"ok": evaluation.status != monochange_core::ChangesetPolicyStatus::Failed,
			"action": "affected_packages",
			"summary": evaluation.summary,
			"evaluation": evaluation,
		})))
	}

	fn lint_catalog(
		&self,
		Parameters(_params): Parameters<EmptyParam>,
	) -> Result<CallToolResult, McpError> {
		let rules = crate::lint::available_lint_rules();
		let presets = crate::lint::available_lint_presets();

		Ok(json_result(json!({
			"ok": true,
			"action": "lint_catalog",
			"summary": format!(
				"Loaded {} lint rule(s) and {} preset(s).",
				rules.len(),
				presets.len()
			),
			"rules": rules,
			"presets": presets,
		})))
	}

	fn lint_explain(
		&self,
		Parameters(params): Parameters<LintExplainParam>,
	) -> Result<CallToolResult, McpError> {
		if let Some(rule) = crate::lint::explain_lint_rule(&params.id) {
			return Ok(json_result(json!({
				"ok": true,
				"action": "lint_explain",
				"kind": "rule",
				"summary": format!("Loaded lint rule `{}`.", rule.id),
				"entry": rule,
			})));
		}

		if let Some(preset) = crate::lint::explain_lint_preset(&params.id) {
			return Ok(json_result(json!({
				"ok": true,
				"action": "lint_explain",
				"kind": "preset",
				"summary": format!("Loaded lint preset `{}`.", preset.id),
				"entry": preset,
			})));
		}

		Ok(json_error_result(json!({
			"ok": false,
			"action": "lint_explain",
			"summary": format!("Unknown lint rule or preset `{}`.", params.id),
			"error": format!("unknown lint rule or preset `{}`", params.id)
		})))
	}

	fn analyze_changes(
		&self,
		Parameters(params): Parameters<AnalyzeChangesParam>,
	) -> Result<CallToolResult, McpError> {
		use monochange_analysis::AnalysisConfig;
		use monochange_analysis::ChangeFrame;

		let root = resolve_root(params.path.as_deref());

		let frame = match params.frame {
			Some(frame_str) => parse_frame(&frame_str),
			None => {
				match ChangeFrame::detect(&root) {
					Ok(f) => f,
					Err(e) => {
						return Ok(json_error_result(json!({
							"ok": false,
							"action": "analyze_changes",
							"root": root,
							"summary": format!("Failed to detect change frame: {e}"),
							"error": e.to_string()
						})));
					}
				}
			}
		};

		let detection_level = params.detection_level.as_deref().map(parse_detection_level);
		let config = AnalysisConfig {
			detection_level: detection_level.unwrap_or_else(|| {
				use monochange_analysis::DetectionLevel;
				DetectionLevel::Signature
			}),
			thresholds: monochange_analysis::GroupingThresholds::default(),
			max_suggestions: params.max_suggestions.unwrap_or(10),
		};

		let analysis = match monochange_analysis::analyze_changes(&root, &frame, &config) {
			Ok(a) => a,
			Err(e) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "analyze_changes",
					"root": root,
					"summary": format!("Analysis failed: {}", e.render()),
					"error": e.render()
				})));
			}
		};

		let analysis_json =
			serde_json::to_value(&analysis).map_err(|e| McpError::internal_error(e.to_string()))?;

		let package_count = analysis.package_analyses.len();
		let semantic_change_count = analysis
			.package_analyses
			.values()
			.map(|package| package.semantic_changes.len())
			.sum::<usize>();

		Ok(json_result(json!({
			"ok": true,
			"action": "analyze_changes",
			"frame": frame.to_string(),
			"analysis": analysis_json,
			"summary": format!(
				"Analyzed {package_count} package(s) and found {semantic_change_count} semantic change(s)",
			)
		})))
	}

	#[coverage(off)]
	fn classify_changes(
		&self,
		Parameters(params): Parameters<ClassifyChangesParam>,
	) -> Result<CallToolResult, McpError> {
		let root = resolve_root(params.path.as_deref());

		let detection_level = match params.detection_level.as_deref() {
			None | Some("signature") => monochange_core::DetectionLevel::Signature,
			Some("basic") => monochange_core::DetectionLevel::Basic,
			Some("semantic") => monochange_core::DetectionLevel::Semantic,
			Some(other) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "classify_changes",
					"root": root,
					"summary": format!(
						"Unsupported detection level `{other}`; expected basic, signature, or semantic"
					),
				})));
			}
		};

		let dependency_propagation = match params.dependency_propagation.as_deref() {
			None | Some("none") => monochange_classification::DependencyPropagation::None,
			Some("public") => monochange_classification::DependencyPropagation::Public,
			Some(other) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "classify_changes",
					"root": root,
					"summary": format!(
						"Unsupported dependency propagation `{other}`; expected none or public"
					),
				})));
			}
		};

		let options = monochange_classification::ClassifyOptions {
			base: params.base,
			head: params.head.unwrap_or_else(|| "HEAD".to_string()),
			release: params.release,
			packages: params.packages,
			detection_level,
			include_unchanged: params.include_unchanged,
			strict: false,
			skip_cli_snapshots: true,
			format: monochange_classification::ClassificationFormat::Json,
			output: None,
			labels: Vec::new(),
			dependency_propagation,
		};

		let output = match monochange_classification::render_change_classification(&root, &options)
		{
			Ok(output) => output,
			Err(error) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "classify_changes",
					"root": root,
					"summary": format!("Classification failed: {}", error.render()),
					"error": error.render()
				})));
			}
		};
		let report: Value = serde_json::from_str(&output)
			.map_err(|error| McpError::internal_error(error.to_string()))?;

		Ok(json_result(json!({
			"ok": true,
			"action": "classify_changes",
			"report": report,
		})))
	}

	fn validate_changeset(
		&self,
		Parameters(params): Parameters<ValidateChangesetParam>,
	) -> Result<CallToolResult, McpError> {
		let root = resolve_root(params.path.as_deref());
		let changeset_path = root.join(&params.changeset_path);

		let configuration = match monochange_config::load_workspace_configuration(&root) {
			Ok(c) => c,
			Err(e) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "validate_changeset",
					"root": root,
					"summary": format!("Failed to load workspace: {}", e.render()),
					"error": e.render()
				})));
			}
		};

		let discovery = match crate::workspace_ops::discover_workspace_with_configuration(
			&root,
			&configuration,
		) {
			Ok(d) => d,
			Err(e) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "validate_changeset",
					"root": root,
					"summary": format!("Failed to discover workspace: {}", e.render()),
					"error": e.render()
				})));
			}
		};

		let loaded = match monochange_config::load_changeset_file(
			&changeset_path,
			&configuration,
			&discovery.packages,
		) {
			Ok(l) => l,
			Err(e) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "validate_changeset",
					"root": root,
					"changeset_path": changeset_path,
					"summary": format!("Failed to load changeset: {}", e.render()),
					"error": e.render()
				})));
			}
		};

		let frame = match monochange_analysis::ChangeFrame::detect(&root) {
			Ok(frame) => frame,
			Err(error) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "validate_changeset",
					"root": root,
					"changeset_path": changeset_path,
					"summary": format!("Failed to detect change frame: {error}"),
					"error": error.to_string()
				})));
			}
		};

		let analysis = match monochange_analysis::analyze_changes(
			&root,
			&frame,
			&monochange_analysis::AnalysisConfig::default(),
		) {
			Ok(analysis) => analysis,
			Err(error) => {
				return Ok(json_error_result(json!({
					"ok": false,
					"action": "validate_changeset",
					"root": root,
					"changeset_path": changeset_path,
					"summary": format!("Semantic analysis failed: {}", error.render()),
					"error": error.render()
				})));
			}
		};

		let issues = validate_changeset_content(&loaded, &analysis);
		let valid = issues.is_empty();
		let lifecycle_status = if issues.iter().any(|issue| issue.severity == "error") {
			"stale"
		} else if issues.is_empty() {
			"current"
		} else {
			"incomplete"
		};

		Ok(json_result(json!({
			"ok": valid,
			"action": "validate_changeset",
			"frame": frame.to_string(),
			"changeset_path": params.changeset_path,
			"valid": valid,
			"issues": issues,
			"lifecycle_status": lifecycle_status,
			"summary": if valid {
				"Changeset validation passed".to_string()
			} else {
				format!("Found {} validation issue(s)", issues.len())
			}
		})))
	}
}

/// Run the stdio MCP server used by `monochange mcp`.
#[coverage(off)]
pub async fn run_server() {
	let server = MonochangeMcpServer::new();
	let mut reader = std::io::BufReader::new(std::io::stdin());
	let mut writer = std::io::stdout();

	if let Err(error) = server.serve_io(&mut reader, &mut writer).await {
		eprintln!("monochange-mcp: failed to serve stdio: {error}");
	}
}

#[allow(clippy::disallowed_methods)]
#[cfg(test)]
#[path = "__tests__/mcp_tests.rs"]
mod tests;
