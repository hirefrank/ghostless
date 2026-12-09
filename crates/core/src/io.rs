//! Shared atomic file writes, UTC timestamps, text previews, digests,
//! advisory locks, and Python-compatible JSON/float formatting.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;
use serde_json::ser::{Formatter, Serializer};
use sha2::{Digest, Sha256};
use tempfile::Builder;

use crate::error::CoreError;

/// Write UTF-8 text atomically via a sibling temporary file, fsync, and rename.
pub fn atomic_write_text(path: &Path, text: &str) -> Result<(), CoreError> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("ghostless");
    let prefix = format!(".{file_name}.");
    let mut tmp = Builder::new().prefix(&prefix).tempfile_in(parent)?;
    tmp.write_all(text.as_bytes())?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|err| CoreError::Io(err.error))?;
    Ok(())
}

/// JSON whitespace formatting style matching Python's `json.dumps`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonStyle {
    /// `json.dumps(v, separators=(",", ":"))`
    Compact,
    /// `json.dumps(v)` (default `(", ", ": ")`)
    Default,
    /// `json.dumps(v, indent=2)`
    Pretty,
}

/// Serialize `value` as indented JSON with a trailing newline and write atomically.
pub fn atomic_write_json<T: Serialize>(
    path: &Path,
    value: &T,
    sort_keys: bool,
    ensure_ascii: bool,
) -> Result<(), CoreError> {
    let mut encoded = to_python_json(value, JsonStyle::Pretty, sort_keys, ensure_ascii)?;
    encoded.push('\n');
    atomic_write_text(path, &encoded)
}

/// Serialize `value` using Python `json.dumps`-compatible float formatting,
/// key ordering, NaN/Infinity rejection, and `ensure_ascii` behavior.
pub fn to_python_json<T: Serialize>(
    value: &T,
    style: JsonStyle,
    sort_keys: bool,
    ensure_ascii: bool,
) -> Result<String, CoreError> {
    let mut buf = Vec::new();
    let formatter = PythonJsonFormatter::new(style, ensure_ascii);
    let mut raw_ser = Serializer::with_formatter(&mut buf, formatter);
    if sort_keys {
        let mut check_buf = Vec::new();
        let mut check_raw = Serializer::new(&mut check_buf);
        value.serialize(StrictFloatSerializer(&mut check_raw))?;
        let val: Value = serde_json::from_slice(&check_buf)?;
        let sorted = sort_json_keys(val);
        sorted.serialize(StrictFloatSerializer(&mut raw_ser))?;
    } else {
        value.serialize(StrictFloatSerializer(&mut raw_ser))?;
    }
    String::from_utf8(buf)
        .map_err(|err| CoreError::Io(io::Error::new(io::ErrorKind::InvalidData, err)))
}

struct StrictFloatSerializer<S>(S);

impl<S: serde::Serializer> serde::Serializer for StrictFloatSerializer<S> {
    type Ok = S::Ok;
    type Error = S::Error;
    type SerializeSeq = StrictCompound<S::SerializeSeq>;
    type SerializeTuple = StrictCompound<S::SerializeTuple>;
    type SerializeTupleStruct = StrictCompound<S::SerializeTupleStruct>;
    type SerializeTupleVariant = StrictCompound<S::SerializeTupleVariant>;
    type SerializeMap = StrictCompound<S::SerializeMap>;
    type SerializeStruct = StrictCompound<S::SerializeStruct>;
    type SerializeStructVariant = StrictCompound<S::SerializeStructVariant>;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_bool(v)
    }
    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_i8(v)
    }
    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_i16(v)
    }
    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_i32(v)
    }
    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_i64(v)
    }
    fn serialize_i128(self, v: i128) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_i128(v)
    }
    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_u8(v)
    }
    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_u16(v)
    }
    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_u32(v)
    }
    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_u64(v)
    }
    fn serialize_u128(self, v: u128) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_u128(v)
    }
    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        if !v.is_finite() {
            return Err(serde::ser::Error::custom(
                "Out of range float values are not JSON compliant",
            ));
        }
        self.0.serialize_f32(v)
    }
    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        if !v.is_finite() {
            return Err(serde::ser::Error::custom(
                "Out of range float values are not JSON compliant",
            ));
        }
        self.0.serialize_f64(v)
    }
    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_char(v)
    }
    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_str(v)
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_bytes(v)
    }
    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_none()
    }
    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_some(&StrictValue(value))
    }
    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_unit()
    }
    fn serialize_unit_struct(self, name: &'static str) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_unit_struct(name)
    }
    fn serialize_unit_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_unit_variant(name, variant_index, variant)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_newtype_struct(name, &StrictValue(value))
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.0
            .serialize_newtype_variant(name, variant_index, variant, &StrictValue(value))
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Ok(StrictCompound(self.0.serialize_seq(len)?))
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Ok(StrictCompound(self.0.serialize_tuple(len)?))
    }
    fn serialize_tuple_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Ok(StrictCompound(self.0.serialize_tuple_struct(name, len)?))
    }
    fn serialize_tuple_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Ok(StrictCompound(self.0.serialize_tuple_variant(
            name,
            variant_index,
            variant,
            len,
        )?))
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(StrictCompound(self.0.serialize_map(len)?))
    }
    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(StrictCompound(self.0.serialize_struct(name, len)?))
    }
    fn serialize_struct_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Ok(StrictCompound(self.0.serialize_struct_variant(
            name,
            variant_index,
            variant,
            len,
        )?))
    }
}

struct StrictValue<'a, T: ?Sized>(&'a T);

impl<T: ?Sized + Serialize> Serialize for StrictValue<'_, T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(StrictFloatSerializer(serializer))
    }
}

struct StrictCompound<C>(C);

impl<C: serde::ser::SerializeSeq> serde::ser::SerializeSeq for StrictCompound<C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.0.serialize_element(&StrictValue(value))
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.0.end()
    }
}

impl<C: serde::ser::SerializeTuple> serde::ser::SerializeTuple for StrictCompound<C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.0.serialize_element(&StrictValue(value))
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.0.end()
    }
}

impl<C: serde::ser::SerializeTupleStruct> serde::ser::SerializeTupleStruct for StrictCompound<C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.0.serialize_field(&StrictValue(value))
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.0.end()
    }
}

impl<C: serde::ser::SerializeTupleVariant> serde::ser::SerializeTupleVariant for StrictCompound<C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.0.serialize_field(&StrictValue(value))
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.0.end()
    }
}

impl<C: serde::ser::SerializeMap> serde::ser::SerializeMap for StrictCompound<C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        self.0.serialize_key(&StrictValue(key))
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.0.serialize_value(&StrictValue(value))
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.0.end()
    }
}

impl<C: serde::ser::SerializeStruct> serde::ser::SerializeStruct for StrictCompound<C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.0.serialize_field(key, &StrictValue(value))
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.0.end()
    }
}

impl<C: serde::ser::SerializeStructVariant> serde::ser::SerializeStructVariant
    for StrictCompound<C>
{
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.0.serialize_field(key, &StrictValue(value))
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.0.end()
    }
}

fn sort_json_keys(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(sort_json_keys).collect()),
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map
                .into_iter()
                .map(|(k, v)| (k, sort_json_keys(v)))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut sorted = serde_json::Map::with_capacity(entries.len());
            for (k, v) in entries {
                sorted.insert(k, v);
            }
            Value::Object(sorted)
        }
        other => other,
    }
}

/// Format an `f64` identically to Python's `json.dumps` / `repr(float)`.
///
/// Returns `None` for `NaN` or `Infinity` (rejected like `allow_nan=False`).
pub fn format_python_float(value: f64) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    if value == 0.0 {
        return Some(if value.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        });
    }

    let neg = value.is_sign_negative();
    let abs = value.abs();
    let sci = format!("{abs:e}");
    let (mantissa, exp_str) = sci.split_once('e')?;
    let exp: i32 = exp_str.parse().ok()?;

    let mut out = String::new();
    if neg {
        out.push('-');
    }

    if (-4..16).contains(&exp) {
        let digits: String = mantissa.chars().filter(|&c| c != '.').collect();
        let point_pos = exp + 1;
        if point_pos <= 0 {
            out.push_str("0.");
            for _ in 0..(-point_pos) {
                out.push('0');
            }
            out.push_str(&digits);
        } else if (point_pos as usize) >= digits.len() {
            out.push_str(&digits);
            for _ in 0..((point_pos as usize) - digits.len()) {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            let split = point_pos as usize;
            out.push_str(&digits[..split]);
            out.push('.');
            out.push_str(&digits[split..]);
        }
    } else {
        out.push_str(mantissa);
        out.push('e');
        if exp >= 0 {
            out.push('+');
        } else {
            out.push('-');
        }
        let abs_exp = exp.unsigned_abs();
        if abs_exp < 10 {
            out.push('0');
        }
        out.push_str(&abs_exp.to_string());
    }
    Some(out)
}

/// Round an `f64` using Python's half-to-even (`round(x, ndigits)`) semantics.
///
/// Uses Rust's exact decimal formatter (round-half-to-even on the true IEEE-754
/// binary value) so dyadic edge cases like `2.675` and `1.005` match CPython.
pub fn round_half_to_even(value: f64, ndigits: i32) -> f64 {
    if !value.is_finite() {
        return value;
    }
    if ndigits == 0 {
        return value.round_ties_even();
    }
    if ndigits > 0 {
        let prec = ndigits as usize;
        let formatted = format!("{value:.prec$}");
        formatted.parse::<f64>().unwrap_or(value)
    } else {
        let factor = 10_f64.powi(-ndigits);
        (value / factor).round_ties_even() * factor
    }
}

struct PythonJsonFormatter {
    style: JsonStyle,
    ensure_ascii: bool,
    current_indent: usize,
    has_value: bool,
}

impl PythonJsonFormatter {
    fn new(style: JsonStyle, ensure_ascii: bool) -> Self {
        Self {
            style,
            ensure_ascii,
            current_indent: 0,
            has_value: false,
        }
    }

    fn write_indent<W: Write + ?Sized>(&self, writer: &mut W) -> io::Result<()> {
        for _ in 0..self.current_indent {
            writer.write_all(b"  ")?;
        }
        Ok(())
    }
}

impl Formatter for PythonJsonFormatter {
    fn write_f32<W: Write + ?Sized>(&mut self, writer: &mut W, value: f32) -> io::Result<()> {
        self.write_f64(writer, f64::from(value))
    }

    fn write_f64<W: Write + ?Sized>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        let formatted = format_python_float(value).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Out of range float values are not JSON compliant",
            )
        })?;
        writer.write_all(formatted.as_bytes())
    }

    fn write_string_fragment<W: Write + ?Sized>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        if !self.ensure_ascii || fragment.is_ascii() {
            return writer.write_all(fragment.as_bytes());
        }
        for ch in fragment.chars() {
            if ch.is_ascii() {
                let mut buf = [0u8; 1];
                ch.encode_utf8(&mut buf);
                writer.write_all(&buf)?;
            } else {
                let mut utf16 = [0u16; 2];
                for unit in ch.encode_utf16(&mut utf16) {
                    write!(writer, "\\u{unit:04x}")?;
                }
            }
        }
        Ok(())
    }

    fn begin_array<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        if self.style == JsonStyle::Pretty {
            self.current_indent += 1;
            self.has_value = false;
        }
        writer.write_all(b"[")
    }

    fn end_array<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        if self.style == JsonStyle::Pretty {
            self.current_indent -= 1;
            if self.has_value {
                writer.write_all(b"\n")?;
                self.write_indent(writer)?;
            }
        }
        writer.write_all(b"]")
    }

    fn begin_array_value<W: Write + ?Sized>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        match self.style {
            JsonStyle::Compact => {
                if !first {
                    writer.write_all(b",")?;
                }
            }
            JsonStyle::Default => {
                if !first {
                    writer.write_all(b", ")?;
                }
            }
            JsonStyle::Pretty => {
                writer.write_all(if first { b"\n" } else { b",\n" })?;
                self.write_indent(writer)?;
            }
        }
        Ok(())
    }

    fn end_array_value<W: Write + ?Sized>(&mut self, _writer: &mut W) -> io::Result<()> {
        if self.style == JsonStyle::Pretty {
            self.has_value = true;
        }
        Ok(())
    }

    fn begin_object<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        if self.style == JsonStyle::Pretty {
            self.current_indent += 1;
            self.has_value = false;
        }
        writer.write_all(b"{")
    }

    fn end_object<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        if self.style == JsonStyle::Pretty {
            self.current_indent -= 1;
            if self.has_value {
                writer.write_all(b"\n")?;
                self.write_indent(writer)?;
            }
        }
        writer.write_all(b"}")
    }

    fn begin_object_key<W: Write + ?Sized>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        match self.style {
            JsonStyle::Compact => {
                if !first {
                    writer.write_all(b",")?;
                }
            }
            JsonStyle::Default => {
                if !first {
                    writer.write_all(b", ")?;
                }
            }
            JsonStyle::Pretty => {
                writer.write_all(if first { b"\n" } else { b",\n" })?;
                self.write_indent(writer)?;
            }
        }
        Ok(())
    }

    fn begin_object_value<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        match self.style {
            JsonStyle::Compact => writer.write_all(b":"),
            JsonStyle::Default | JsonStyle::Pretty => writer.write_all(b": "),
        }
    }

    fn end_object_value<W: Write + ?Sized>(&mut self, _writer: &mut W) -> io::Result<()> {
        if self.style == JsonStyle::Pretty {
            self.has_value = true;
        }
        Ok(())
    }
}

/// Convert seconds since Unix epoch to `(year, month, day, hour, minute, second)` in UTC.
/// Uses Howard Hinnant's civil-from-days algorithm.
fn unix_secs_to_utc(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400) as u32;
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32, hour, minute, second)
}

fn current_unix_secs() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(dur) => dur.as_secs() as i64,
        Err(err) => -(err.duration().as_secs() as i64),
    }
}

/// Current UTC timestamp in ISO-8601 second precision (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn utc_now_iso() -> String {
    let (year, month, day, hour, minute, second) = unix_secs_to_utc(current_unix_secs());
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Current UTC calendar date in `YYYY-MM-DD` format.
pub fn utc_today() -> String {
    let (year, month, day, _, _, _) = unix_secs_to_utc(current_unix_secs());
    format!("{year:04}-{month:02}-{day:02}")
}

/// Collapse whitespace and truncate `text` to at most `limit` Unicode scalar values.
pub fn text_preview(text: &str, limit: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = collapsed.chars().count();
    if count <= limit {
        return collapsed;
    }
    let keep = limit.saturating_sub(1);
    let prefix: String = collapsed.chars().take(keep).collect();
    let mut out = prefix.trim_end().to_string();
    out.push('…');
    out
}

/// Return the lowercase hex SHA-256 digest of raw bytes.
pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Return the lowercase hex SHA-256 digest of a UTF-8 string.
pub fn sha256_text(text: &str) -> String {
    sha256_bytes(text.as_bytes())
}

/// Format a string identically to Python's `repr(s)` for error messages.
pub fn py_repr_str(s: &str) -> String {
    let use_double = s.contains('\'') && !s.contains('"');
    let quote = if use_double { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c == '\x7f' => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Acquire an OS advisory exclusive lock on `lock_path` for the duration of `f`.
///
/// Uses `std::fs::File::lock` (stable since Rust 1.89) to serialize concurrent
/// CLI and Studio read-modify-write cycles on shared project files.
pub fn with_file_lock<T>(
    lock_path: &Path,
    f: impl FnOnce() -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    if let Some(parent) = lock_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let file: File = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)?;
    file.lock()?;
    let result = f();
    let _ = file.unlock();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::TempDir;

    #[test]
    fn atomic_write_text_and_json_match_python() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("nested").join("config.json");
        let payload = json!({"b": 1, "a": 2, "note": "café — ok"});
        atomic_write_json(&target, &payload, true, false).unwrap();
        let content = fs::read_to_string(&target).unwrap();
        assert_eq!(
            content,
            "{\n  \"a\": 2,\n  \"b\": 1,\n  \"note\": \"café — ok\"\n}\n"
        );

        // Ensure no leftover temp files remain.
        let mut names: Vec<String> = fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, vec!["config.json"]);
    }

    #[test]
    fn json_float_formatting_matches_python() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (0.1, "0.1"),
            (0.25, "0.25"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1e20, "1e+20"),
            (1e-4, "0.0001"),
            (1e-5, "1e-05"),
            (1e-6, "1e-06"),
            (1.5e-5, "1.5e-05"),
            (1.23456789e20, "1.23456789e+20"),
            (1e100, "1e+100"),
            (-1e20, "-1e+20"),
        ];
        for (val, expected) in cases {
            assert_eq!(
                format_python_float(val).as_deref(),
                Some(expected),
                "val={val}"
            );
            let encoded = to_python_json(&val, JsonStyle::Compact, false, false).unwrap();
            assert_eq!(encoded, expected, "json val={val}");
        }
        assert!(format_python_float(f64::NAN).is_none());
        assert!(format_python_float(f64::INFINITY).is_none());
        assert!(format_python_float(f64::NEG_INFINITY).is_none());
        assert!(to_python_json(&f64::NAN, JsonStyle::Compact, false, false).is_err());
    }

    #[test]
    fn json_ensure_ascii_and_insertion_order() {
        let mut map = serde_json::Map::new();
        map.insert("z".into(), json!("café"));
        map.insert("a".into(), json!("😀"));
        let val = Value::Object(map);

        let utf8 = to_python_json(&val, JsonStyle::Compact, false, false).unwrap();
        assert_eq!(utf8, "{\"z\":\"café\",\"a\":\"😀\"}");

        let ascii = to_python_json(&val, JsonStyle::Compact, false, true).unwrap();
        assert_eq!(ascii, "{\"z\":\"caf\\u00e9\",\"a\":\"\\ud83d\\ude00\"}");

        let sorted = to_python_json(&val, JsonStyle::Compact, true, false).unwrap();
        assert_eq!(sorted, "{\"a\":\"😀\",\"z\":\"café\"}");
    }

    #[test]
    fn round_half_to_even_matches_python() {
        assert_eq!(round_half_to_even(2.5, 0), 2.0);
        assert_eq!(round_half_to_even(3.5, 0), 4.0);
        assert_eq!(round_half_to_even(-2.5, 0), -2.0);
        assert_eq!(round_half_to_even(-3.5, 0), -4.0);
        assert_eq!(round_half_to_even(1.25, 1), 1.2);
        assert_eq!(round_half_to_even(1.35, 1), 1.4);
        assert_eq!(round_half_to_even(2.675, 2), 2.67);
        assert_eq!(round_half_to_even(1.005, 2), 1.0);
        assert_eq!(round_half_to_even(15.0, -1), 20.0);
        assert_eq!(round_half_to_even(25.0, -1), 20.0);
    }

    #[test]
    fn utc_now_and_today_and_preview_and_sha256() {
        let iso = utc_now_iso();
        assert_eq!(iso.len(), 20);
        assert!(iso.ends_with('Z'));
        assert_eq!(&iso[4..5], "-");
        assert_eq!(&iso[7..8], "-");
        assert_eq!(&iso[10..11], "T");
        assert_eq!(&iso[13..14], ":");
        assert_eq!(&iso[16..17], ":");

        let today = utc_today();
        assert_eq!(today, &iso[..10]);

        assert_eq!(unix_secs_to_utc(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(unix_secs_to_utc(1_767_358_800), (2026, 1, 2, 13, 0, 0));

        assert_eq!(text_preview("  one   two\nthree  ", 80), "one two three");
        assert_eq!(text_preview("abcdefghi", 5), "abcd…");
        assert_eq!(text_preview("café naïve", 5), "café…");

        assert_eq!(
            sha256_text("hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn file_lock_runs_closure() {
        let tmp = TempDir::new().unwrap();
        let lock = tmp.path().join(".lock");
        let out = with_file_lock(&lock, || Ok(42)).unwrap();
        assert_eq!(out, 42);
        assert!(lock.is_file());
    }
}
