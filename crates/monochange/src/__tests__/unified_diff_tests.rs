use super::*;

#[test]
fn unified_diff_handles_identical_insert_delete_modify_and_multi_hunks() {
	assert_eq!(render_unified_diff("a\nb\n", "a\nb\n", "a/f", "b/f", 3), "");

	let added = render_unified_diff("", "line1\nline2\n", "a/f", "b/f", 3);
	assert_eq!(added, "--- a/f\n+++ b/f\n@@ -0,0 +1,2 @@\n+line1\n+line2");

	let removed = render_unified_diff("line1\n", "", "a/f", "b/f", 3);
	assert_eq!(removed, "--- a/f\n+++ b/f\n@@ -1 +0,0 @@\n-line1");

	let modified = render_unified_diff("a\nb\nc\n", "a\nB\nc\n", "a/f", "b/f", 3);
	assert_eq!(
		modified,
		"--- a/f\n+++ b/f\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c"
	);

	let no_nl = render_unified_diff("old", "new", "a/f", "b/f", 3);
	assert!(no_nl.contains("-old\n\\ No newline at end of file"));
	assert!(no_nl.contains("+new\n\\ No newline at end of file"));

	let before = (1..=20).map(|i| format!("line {i}\n")).collect::<String>();
	let after = (1..=20)
		.map(|i| {
			if i == 2 {
				"LINE 2\n".to_string()
			} else if i == 19 {
				"LINE 19\n".to_string()
			} else {
				format!("line {i}\n")
			}
		})
		.collect::<String>();
	let split = render_unified_diff(&before, &after, "a/f", "b/f", 2);
	assert_eq!(split.matches("@@ -").count(), 2);
	assert!(split.contains("-line 2\n+LINE 2"));
	assert!(split.contains("-line 19\n+LINE 19"));
}
