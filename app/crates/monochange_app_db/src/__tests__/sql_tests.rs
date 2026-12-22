//! Tests for binding values and reading rows of hand-written SQL.

// `#[tokio::test]` generates `Builder::expect("Failed building the Runtime")`
// internally; the app code below never calls `Result::expect` directly.
#![allow(clippy::disallowed_methods)]

use chrono::DateTime;
use chrono::Utc;

use crate::DbError;
use crate::DbPool;
use crate::sql;

async fn memory() -> DbPool {
	crate::create_pool("sqlite::memory:")
		.await
		.unwrap_or_else(|error| panic!("open an in-memory database: {error}"))
}

#[tokio::test]
async fn placeholders_follow_their_numbers_and_not_their_order_in_the_sql() {
	let pool = memory().await;

	let swapped: (String, String, String) = sql::query("SELECT ?2, ?1, ?2")
		.bind("first")
		.bind("second")
		.one(&pool)
		.await
		.unwrap_or_else(|error| panic!("select placeholders: {error}"));

	assert_eq!(swapped, ("second".into(), "first".into(), "second".into()));
}

#[tokio::test]
async fn every_bound_type_reads_back_as_it_was() {
	let pool = memory().await;
	let at = DateTime::from_timestamp_millis(1_798_000_000_123)
		.unwrap_or_else(|| panic!("a valid timestamp"));

	let row: (
		i32,
		i64,
		i64,
		bool,
		String,
		String,
		Option<String>,
		DateTime<Utc>,
	) = sql::query("SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8")
		.bind(i32::MIN)
		.bind(i64::MAX)
		.bind(u32::MAX)
		.bind(true)
		.bind("borrowed")
		.bind("owned".to_owned())
		.bind(None::<&str>)
		.bind(at)
		.one(&pool)
		.await
		.unwrap_or_else(|error| panic!("select every type: {error}"));

	assert_eq!(
		row,
		(
			i32::MIN,
			i64::MAX,
			i64::from(u32::MAX),
			true,
			"borrowed".into(),
			"owned".into(),
			None,
			at
		)
	);
}

#[tokio::test]
async fn timestamps_written_by_earlier_releases_still_read() {
	let pool = memory().await;

	let at: (DateTime<Utc>, i64) = sql::query("SELECT '2026-12-22T07:53:00.123456789+00:00', 1")
		.one(&pool)
		.await
		.unwrap_or_else(|error| panic!("read an earlier timestamp: {error}"));

	assert_eq!(at.0.timestamp_subsec_nanos(), 123_456_789);
}

#[tokio::test]
async fn ids_bind_as_one_list_of_any_length() {
	let pool = memory().await;
	let ids: Vec<i32> = (1..=40_000).collect();

	let count: i64 = sql::query(
		"SELECT count(*) FROM json_each(?1) WHERE value IN (SELECT value FROM json_each(?2))",
	)
	.bind_ids(&ids)
	.bind_ids(&[2_i64, 39_999, 50_000])
	.one(&pool)
	.await
	.unwrap_or_else(|error| panic!("count listed ids: {error}"));
	assert_eq!(count, 2);

	let none: i64 = sql::query("SELECT count(*) FROM json_each(?1)")
		.bind_ids::<i32>(&[])
		.one(&pool)
		.await
		.unwrap_or_else(|error| panic!("count no ids: {error}"));
	assert_eq!(none, 0);
}

#[tokio::test]
async fn a_missing_row_is_none_or_not_found() {
	let pool = memory().await;
	let nothing = sql::query("SELECT 1 WHERE 1 = 0");

	assert!(matches!(
		nothing.clone().first::<i64>(&pool).await,
		Ok(None)
	));
	assert!(matches!(
		nothing.one::<i64>(&pool).await,
		Err(DbError::NotFound { .. })
	));
}

#[tokio::test]
async fn rows_that_do_not_fit_their_type_are_errors() {
	let pool = memory().await;

	for (sql, problem) in [
		("SELECT 1, 2, 3", "more columns"),
		("SELECT 1", "fewer columns"),
		("SELECT 1, 'two'", "expected integer, found text"),
		("SELECT 1, NULL", "expected integer, found null"),
	] {
		let error = sql::query(sql)
			.first::<(i64, i64)>(&pool)
			.await
			.map_or_else(|error| error, |row| panic!("{sql} read as {row:?}"));

		assert!(matches!(error, DbError::Decode(_)), "{sql}: {error:?}");
		assert!(
			crate::describe(&error).contains(problem),
			"{sql}: {}",
			crate::describe(&error)
		);
	}
}
