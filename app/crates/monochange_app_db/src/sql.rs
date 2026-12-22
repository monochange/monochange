//! SQL written by hand, over leptoskit's database handle.
//!
//! leptoskit's declared tables need keys the app chooses, such as
//! `Id<T>`, while this app's tables are keyed by integers `SQLite` assigns.
//! Until they can be declared, the app writes its own SQL and this module binds
//! its values and reads its rows, on a [`DbPool`](crate::DbPool) or inside a
//! [`Tx`](leptoskit_db::Tx) alike.
//!
//! Number placeholders `?1`, `?2`, and so on. `SQLite` numbers `$1`-style names
//! in the order they first appear, not by their digits.

use chrono::DateTime;
use chrono::Utc;
use leptoskit_db::Column;
use leptoskit_db::Connection;
use leptoskit_db::DbError;
use leptoskit_db::DecodeError;
use leptoskit_db::Read;
use leptoskit_db::Result;
use leptoskit_db::Statement;
use leptoskit_db::Value;

/// A statement and the values bound to it so far.
#[derive(Debug, Clone)]
#[must_use = "a query does nothing until it runs"]
pub struct Query {
	statement: Statement,
}

/// Starts a statement.
pub fn query(sql: impl Into<String>) -> Query {
	Query {
		statement: Statement::new(sql, Vec::new()),
	}
}

impl Query {
	/// Binds the next placeholder.
	pub fn bind(mut self, value: impl Bind) -> Self {
		self.statement.args.push(value.into_value());
		self
	}

	/// Binds the next placeholder to a JSON array of `ids`, for
	/// `IN (SELECT value FROM json_each(?1))`. The SQL stays the same however
	/// many ids there are, so its prepared statement is reused.
	pub fn bind_ids<T: Copy + Into<i64>>(mut self, ids: &[T]) -> Self {
		let ids = ids.iter().copied().map(Into::into).collect::<Vec<i64>>();
		self.statement
			.args
			.push(Value::Json(serde_json::Value::from(ids)));
		self
	}

	/// Runs the statement and returns how many rows it changed.
	///
	/// # Errors
	/// Returns the database's failure.
	pub async fn execute(self, connection: &impl Connection) -> Result<u64> {
		connection.execute(self.statement).await
	}

	/// Every row.
	///
	/// # Errors
	/// Returns the database's failure, or a row `T` can't be read from.
	pub async fn all<T: FromRow>(self, connection: &impl Read) -> Result<Vec<T>> {
		connection
			.fetch(self.statement)
			.await?
			.into_iter()
			.map(Row::read)
			.collect()
	}

	/// The first row, if there is one.
	///
	/// # Errors
	/// Returns the database's failure, or a row `T` can't be read from.
	pub async fn first<T: FromRow>(self, connection: &impl Read) -> Result<Option<T>> {
		connection
			.fetch(self.statement)
			.await?
			.into_iter()
			.next()
			.map(Row::read)
			.transpose()
	}

	/// The first row of a statement that always has one.
	///
	/// # Errors
	/// Returns [`DbError::NotFound`] without a row, the database's failure, or
	/// a row `T` can't be read from.
	pub async fn one<T: FromRow>(self, connection: &impl Read) -> Result<T> {
		self.first(connection).await?.ok_or_else(|| {
			DbError::NotFound {
				table: "requested".to_owned(),
			}
		})
	}
}

/// A row's values, read from left to right.
#[derive(Debug)]
pub struct Row {
	values: std::vec::IntoIter<Value>,
}

impl Row {
	fn read<T: FromRow>(values: Vec<Value>) -> Result<T> {
		let mut row = Self {
			values: values.into_iter(),
		};
		let decoded = T::from_row(&mut row)?;

		// A column nobody read means the SQL and the type have drifted apart.
		if row.values.len() > 0 {
			return Err(DecodeError::custom("the row has more columns than its type reads").into());
		}

		Ok(decoded)
	}

	/// The next column.
	///
	/// # Errors
	/// Returns [`DbError::Decode`] when the value isn't a `T`, or no column is
	/// left.
	pub fn take<T: Column>(&mut self) -> Result<T> {
		let value = self
			.values
			.next()
			.ok_or_else(|| DecodeError::custom("the row has fewer columns than its type reads"))?;
		Ok(T::from_value(value)?)
	}

	/// Leaves the remaining columns unread, such as those of an outer join that
	/// matched nothing.
	pub fn skip_rest(&mut self) {
		self.values.by_ref().for_each(drop);
	}
}

/// A type read from one row.
pub trait FromRow: Sized {
	/// Takes this type's columns, in the order the SQL selects them.
	///
	/// # Errors
	/// Returns [`DbError::Decode`] when a column doesn't fit.
	fn from_row(row: &mut Row) -> Result<Self>;
}

macro_rules! single_columns {
	($($ty:ty),* $(,)?) => {
		$(
			impl FromRow for $ty {
				fn from_row(row: &mut Row) -> Result<Self> {
					row.take()
				}
			}

			impl FromRow for Option<$ty> {
				fn from_row(row: &mut Row) -> Result<Self> {
					row.take()
				}
			}
		)*
	};
}

single_columns!(bool, i32, i64, String);

macro_rules! tuples {
	($(($($column:ident),+)),* $(,)?) => {
		$(impl<$($column: Column),+> FromRow for ($($column,)+) {
			fn from_row(row: &mut Row) -> Result<Self> {
				Ok(($(row.take::<$column>()?,)+))
			}
		})*
	};
}

tuples!(
	(A, B),
	(A, B, C),
	(A, B, C, D),
	(A, B, C, D, E),
	(A, B, C, D, E, F),
	(A, B, C, D, E, F, G),
	(A, B, C, D, E, F, G, H),
);

/// A value a placeholder can stand for.
pub trait Bind {
	/// The value as the database layer carries it.
	fn into_value(self) -> Value;
}

impl Bind for &str {
	fn into_value(self) -> Value {
		Value::Text(self.to_owned())
	}
}

impl Bind for String {
	fn into_value(self) -> Value {
		Value::Text(self)
	}
}

impl Bind for bool {
	fn into_value(self) -> Value {
		Value::Bool(self)
	}
}

impl Bind for i32 {
	fn into_value(self) -> Value {
		Value::Int(self.into())
	}
}

impl Bind for u32 {
	fn into_value(self) -> Value {
		Value::Int(self.into())
	}
}

impl Bind for i64 {
	fn into_value(self) -> Value {
		Value::Int(self)
	}
}

impl Bind for DateTime<Utc> {
	fn into_value(self) -> Value {
		Value::Timestamp(self)
	}
}

impl<T: Bind> Bind for Option<T> {
	fn into_value(self) -> Value {
		self.map_or(Value::Null, Bind::into_value)
	}
}

impl<T: Bind + Clone> Bind for &T {
	fn into_value(self) -> Value {
		self.clone().into_value()
	}
}

#[cfg(test)]
#[path = "__tests__/sql_tests.rs"]
mod tests;
