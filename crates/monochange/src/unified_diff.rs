use std::fmt::Write as _;

const MAX_MYERS_EDITS: usize = 4096;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum DiffOp {
	Equal {
		old_start: usize,
		new_start: usize,
		len: usize,
	},
	Delete {
		old_start: usize,
		len: usize,
	},
	Insert {
		new_start: usize,
		len: usize,
	},
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum LineEdit {
	Equal(usize, usize),
	Delete(usize),
	Insert(usize),
}

/// Render a standard GNU unified diff between `before` and `after`.
pub(crate) fn render_unified_diff(
	before: &str,
	after: &str,
	old_header: &str,
	new_header: &str,
	context_radius: usize,
) -> String {
	if before == after {
		return String::new();
	}

	let old_lines = split_lines_keeping_endings(before);
	let new_lines = split_lines_keeping_endings(after);
	let ops = diff_line_slices(&old_lines, &new_lines);
	let hunks = group_hunks(&ops, context_radius);

	if hunks.is_empty() {
		return String::new();
	}

	let mut out = String::new();
	let _ = writeln!(out, "--- {old_header}");
	let _ = writeln!(out, "+++ {new_header}");

	for hunk in hunks {
		let (old_start, old_len, new_start, new_len) = hunk_ranges(&hunk);
		let _ = write!(out, "@@ -");
		write_range(&mut out, old_start, old_len);
		let _ = write!(out, " +");
		write_range(&mut out, new_start, new_len);
		let _ = writeln!(out, " @@");

		for op in hunk {
			match op {
				DiffOp::Equal { old_start, len, .. } => {
					for idx in old_start..old_start + len {
						if let Some(line) = old_lines.get(idx) {
							write_diff_line(&mut out, ' ', line);
						}
					}
				}
				DiffOp::Delete { old_start, len } => {
					for idx in old_start..old_start + len {
						if let Some(line) = old_lines.get(idx) {
							write_diff_line(&mut out, '-', line);
						}
					}
				}
				DiffOp::Insert { new_start, len } => {
					for idx in new_start..new_start + len {
						if let Some(line) = new_lines.get(idx) {
							write_diff_line(&mut out, '+', line);
						}
					}
				}
			}
		}
	}

	out.trim_end_matches('\n').to_string()
}

fn split_lines_keeping_endings(text: &str) -> Vec<&str> {
	if text.is_empty() {
		return Vec::new();
	}

	text.split_inclusive('\n').collect()
}

fn write_range(out: &mut String, start_zero_based: usize, len: usize) {
	let display_start = if len == 0 {
		start_zero_based
	} else {
		start_zero_based + 1
	};
	if len == 1 {
		let _ = write!(out, "{display_start}");
	} else {
		let _ = write!(out, "{display_start},{len}");
	}
}

fn write_diff_line(out: &mut String, prefix: char, line: &str) {
	out.push(prefix);
	out.push_str(line);
	if !line.ends_with('\n') {
		out.push('\n');
		out.push_str("\\ No newline at end of file\n");
	}
}

fn hunk_ranges(ops: &[DiffOp]) -> (usize, usize, usize, usize) {
	let mut old_start = None;
	let mut new_start = None;
	let mut old_len = 0usize;
	let mut new_len = 0usize;

	for op in ops {
		match *op {
			DiffOp::Equal {
				old_start: os,
				new_start: ns,
				len,
			} => {
				old_start.get_or_insert(os);
				new_start.get_or_insert(ns);
				old_len += len;
				new_len += len;
			}
			DiffOp::Delete { old_start: os, len } => {
				old_start.get_or_insert(os);
				old_len += len;
			}
			DiffOp::Insert { new_start: ns, len } => {
				new_start.get_or_insert(ns);
				new_len += len;
			}
		}
	}

	(
		old_start.unwrap_or(0),
		old_len,
		new_start.unwrap_or(0),
		new_len,
	)
}

fn diff_line_slices(old: &[&str], new: &[&str]) -> Vec<DiffOp> {
	let common_prefix = old
		.iter()
		.zip(new.iter())
		.take_while(|(left, right)| left == right)
		.count();
	let old_rem = old.len() - common_prefix;
	let new_rem = new.len() - common_prefix;
	let common_suffix = old
		.iter()
		.rev()
		.take(old_rem)
		.zip(new.iter().rev().take(new_rem))
		.take_while(|(left, right)| left == right)
		.count();

	let old_mid_end = old.len() - common_suffix;
	let new_mid_end = new.len() - common_suffix;
	let old_mid = old.get(common_prefix..old_mid_end).unwrap_or_default();
	let new_mid = new.get(common_prefix..new_mid_end).unwrap_or_default();

	let mut ops = Vec::new();
	if common_prefix > 0 {
		ops.push(DiffOp::Equal {
			old_start: 0,
			new_start: 0,
			len: common_prefix,
		});
	}

	let middle_edits = myers_line_edits(old_mid, new_mid);
	coalesce_edits(common_prefix, common_prefix, &middle_edits, &mut ops);

	if common_suffix > 0 {
		ops.push(DiffOp::Equal {
			old_start: old_mid_end,
			new_start: new_mid_end,
			len: common_suffix,
		});
	}

	ops
}

fn myers_line_edits(old: &[&str], new: &[&str]) -> Vec<LineEdit> {
	let old_len = old.len();
	let new_len = new.len();

	if old_len == 0 {
		return (0..new_len).map(LineEdit::Insert).collect();
	}
	if new_len == 0 {
		return (0..old_len).map(LineEdit::Delete).collect();
	}

	let max_edits = (old_len + new_len).min(MAX_MYERS_EDITS);
	let offset = max_edits as isize;
	let width = 2 * max_edits + 1;
	let mut frontier = vec![0usize; width];
	let mut trace: Vec<Vec<usize>> = Vec::new();

	for edit_distance in 0..=max_edits {
		let slice_start = max_edits - edit_distance;
		let slice_end = max_edits + edit_distance;
		trace.push(
			frontier
				.get(slice_start..=slice_end)
				.unwrap_or_default()
				.to_vec(),
		);
		let distance_isize = edit_distance as isize;
		let mut diagonal = -distance_isize;

		while diagonal <= distance_isize {
			let idx = (diagonal + offset) as usize;
			let mut old_pos = if diagonal == -distance_isize
				|| (diagonal != distance_isize
					&& frontier.get(idx.saturating_sub(1)).copied().unwrap_or(0)
						< frontier.get(idx + 1).copied().unwrap_or(0))
			{
				frontier.get(idx + 1).copied().unwrap_or(0)
			} else {
				frontier.get(idx.saturating_sub(1)).copied().unwrap_or(0) + 1
			};

			let mut new_pos = (old_pos as isize - diagonal) as usize;
			while old_pos < old_len && new_pos < new_len && old.get(old_pos) == new.get(new_pos) {
				old_pos += 1;
				new_pos += 1;
			}

			if let Some(slot) = frontier.get_mut(idx) {
				*slot = old_pos;
			}

			if old_pos >= old_len && new_pos >= new_len {
				return backtrack_myers(&trace, old_len, new_len);
			}

			diagonal += 2;
		}
	}

	// Fallback for massive inputs exceeding MAX_MYERS_EDITS: replace block cleanly.
	let mut fallback = Vec::with_capacity(old_len + new_len);
	for old_index in 0..old_len {
		fallback.push(LineEdit::Delete(old_index));
	}
	for new_index in 0..new_len {
		fallback.push(LineEdit::Insert(new_index));
	}
	fallback
}

fn backtrack_myers(trace: &[Vec<usize>], old_len: usize, new_len: usize) -> Vec<LineEdit> {
	let mut edits = Vec::new();
	let mut old_pos = old_len;
	let mut new_pos = new_len;

	for (edit_distance, frontier) in trace.iter().enumerate().rev() {
		if edit_distance == 0 {
			while old_pos > 0 && new_pos > 0 {
				old_pos -= 1;
				new_pos -= 1;
				edits.push(LineEdit::Equal(old_pos, new_pos));
			}
			break;
		}

		let distance_isize = edit_distance as isize;
		let diagonal = old_pos as isize - new_pos as isize;
		let idx = (diagonal + distance_isize) as usize;
		let prev_diagonal = if diagonal == -distance_isize
			|| (diagonal != distance_isize
				&& frontier.get(idx.saturating_sub(1)).copied().unwrap_or(0)
					< frontier.get(idx + 1).copied().unwrap_or(0))
		{
			diagonal + 1
		} else {
			diagonal - 1
		};
		let prev_idx = (prev_diagonal + distance_isize) as usize;
		let prev_old = frontier.get(prev_idx).copied().unwrap_or(0);
		let prev_new = (prev_old as isize - prev_diagonal) as usize;

		while old_pos > prev_old && new_pos > prev_new {
			old_pos -= 1;
			new_pos -= 1;
			edits.push(LineEdit::Equal(old_pos, new_pos));
		}

		if old_pos == prev_old {
			new_pos -= 1;
			edits.push(LineEdit::Insert(new_pos));
		} else {
			old_pos -= 1;
			edits.push(LineEdit::Delete(old_pos));
		}
	}

	edits.reverse();
	edits
}

fn coalesce_edits(old_base: usize, new_base: usize, edits: &[LineEdit], ops: &mut Vec<DiffOp>) {
	for edit in edits {
		match *edit {
			LineEdit::Equal(oi, ni) => {
				let os = old_base + oi;
				let ns = new_base + ni;
				if let Some(DiffOp::Equal {
					old_start,
					new_start,
					len,
				}) = ops.last_mut()
					&& *old_start + *len == os
					&& *new_start + *len == ns
				{
					*len += 1;
				} else {
					ops.push(DiffOp::Equal {
						old_start: os,
						new_start: ns,
						len: 1,
					});
				}
			}
			LineEdit::Delete(oi) => {
				let os = old_base + oi;
				if let Some(DiffOp::Delete { old_start, len }) = ops.last_mut()
					&& *old_start + *len == os
				{
					*len += 1;
				} else {
					ops.push(DiffOp::Delete {
						old_start: os,
						len: 1,
					});
				}
			}
			LineEdit::Insert(ni) => {
				let ns = new_base + ni;
				if let Some(DiffOp::Insert { new_start, len }) = ops.last_mut()
					&& *new_start + *len == ns
				{
					*len += 1;
				} else {
					ops.push(DiffOp::Insert {
						new_start: ns,
						len: 1,
					});
				}
			}
		}
	}
}

fn group_hunks(ops: &[DiffOp], context_radius: usize) -> Vec<Vec<DiffOp>> {
	if ops.is_empty() || ops.iter().all(|op| matches!(op, DiffOp::Equal { .. })) {
		return Vec::new();
	}

	let mut hunks = Vec::new();
	let mut current = Vec::new();
	let max_span = context_radius.saturating_mul(2);

	for (index, op) in ops.iter().copied().enumerate() {
		let is_last = index + 1 == ops.len();
		match op {
			DiffOp::Equal {
				old_start,
				new_start,
				len,
			} => {
				if current.is_empty() {
					// Leading context before first change.
					if !is_last && context_radius > 0 {
						let take = len.min(context_radius);
						let skip = len - take;
						current.push(DiffOp::Equal {
							old_start: old_start + skip,
							new_start: new_start + skip,
							len: take,
						});
					}
				} else if is_last {
					// Trailing context after last change.
					if context_radius > 0 {
						let take = len.min(context_radius);
						current.push(DiffOp::Equal {
							old_start,
							new_start,
							len: take,
						});
					}
					hunks.push(std::mem::take(&mut current));
				} else if len > max_span {
					// Split into two hunks.
					if context_radius > 0 {
						current.push(DiffOp::Equal {
							old_start,
							new_start,
							len: context_radius,
						});
					}
					hunks.push(std::mem::take(&mut current));
					if context_radius > 0 {
						let skip = len - context_radius;
						current.push(DiffOp::Equal {
							old_start: old_start + skip,
							new_start: new_start + skip,
							len: context_radius,
						});
					}
				} else {
					current.push(op);
				}
			}
			DiffOp::Delete { .. } | DiffOp::Insert { .. } => {
				current.push(op);
			}
		}
	}

	if !current.is_empty() {
		hunks.push(current);
	}

	hunks
}

#[cfg(test)]
#[path = "__tests__/unified_diff_tests.rs"]
mod tests;
