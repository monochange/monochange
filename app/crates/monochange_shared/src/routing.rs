//! Addresses and URL encoding that several monochange.dev crates share.

/// The site's stylesheet. The leptoskit build writes it there, under the
/// `site` namespace of the plugin's options in `app/leptoskit.toml`.
pub const WEBSITE_STYLESHEET: &str = "/pkg/site/monochange_app.css";

/// Encode a single query-string value using WHATWG `application/x-www-form-urlencoded`
/// percent-encoding without pulling the `url`/`idna`/`icu` Unicode tables into
/// native and extension guests.
#[must_use]
pub fn form_urlencoded_component(input: &str) -> String {
	fn hex_digit(nibble: u8) -> char {
		if nibble < 10 {
			char::from(b'0' + nibble)
		} else {
			char::from(b'A' + (nibble - 10))
		}
	}

	let mut out = String::with_capacity(input.len());

	for byte in input.bytes() {
		match byte {
			b' ' => out.push('+'),
			b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
				out.push(char::from(byte));
			}
			other => {
				out.push('%');
				out.push(hex_digit(other >> 4));
				out.push(hex_digit(other & 0x0f));
			}
		}
	}

	out
}

#[cfg(test)]
#[path = "__tests__/routing_tests.rs"]
mod tests;
