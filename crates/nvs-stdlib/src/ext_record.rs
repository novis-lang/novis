//! A `Core` value class as the record `wit/nvs-ext/types.wit` defines for it, both ways: the seam the
//! extension host crosses one through (`rule:packaging/a-value-crosses-as-its-wit-type`).
//!
//! The instance is this crate's to read and to allocate, so the host never sees a slot. [`parts`]
//! reads an instance into its record's fields, in the record's order, and [`built`] makes a fresh
//! instance from fields a guest returned. Each class's half lives beside its layout, in the module
//! that owns it.
//!
//! **A guest's fields are checked as a program's arguments would be.** [`built`] goes through the
//! class's own validation: a date no calendar has, a zone the database does not know, a URI that
//! does not parse and a key that does not read are refused, so a guest cannot make an instance no
//! `Core` member could have made. A `Core\Crypto\PublicKey` crosses as its SubjectPublicKeyInfo
//! alone, and its kind is read from it again: the first of `P256`, `X25519`, `Ed25519`,
//! `RsaPkcs1` and `RsaPss` that reads it, so an RSA key comes back as `RsaPkcs1`.
//!
//! **An extension's resource is an object too**, of a class [`resource`] makes for its full name
//! the first time one crosses back. Its one slot is the number its request keeps the resource
//! under, and [`resource_of`] reads it back when the program passes the object to a guest.

use parking_lot::Mutex;

use nvs_runtime::{ClassDesc, ClassTable, NvsObj, Value};

/// Every `Core` value class that crosses. `nvs_ext::types::CORE_CLASSES` is the list with each
/// record's fields, and `tests/ext_world.rs` holds the two equal.
pub const CLASSES: &[&str] = &[
    "Core\\BigInt",
    "Core\\Uuid",
    "Core\\Uri",
    "Core\\Crypto\\PublicKey",
    "Core\\Time\\Instant",
    "Core\\Time\\DateTime",
    "Core\\Time\\Date",
    "Core\\Time\\TimeOfDay",
    "Core\\Time\\Duration",
    "Core\\Time\\Zone",
];

/// One field of a record, in the types a record field may have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// A `bool`.
    Bool(bool),
    /// An `s64`.
    Int(i64),
    /// A `u64`.
    Uint(u64),
    /// A `string`.
    String(String),
    /// A `list<u8>`.
    Bytes(Vec<u8>),
}

/// The class of `value` and its record's fields in order, or `None` where `value` is not an
/// instance of a `Core` value class that crosses.
///
/// # Errors
///
/// Where an instance's slots hold what its class never writes.
pub fn parts(value: Value) -> Option<Result<(&'static str, Vec<Part>), String>> {
    let class = value.class_name()?;
    let class = *CLASSES.iter().find(|crossing| **crossing == class)?;
    let read = match class {
        "Core\\Uuid" => crate::uuid::ext_parts(value),
        "Core\\BigInt" => crate::bigint::ext_parts(value),
        "Core\\Uri" => crate::uri::ext_parts(value),
        "Core\\Crypto\\PublicKey" => crate::crypto::ext_parts(value),
        _ => crate::time::ext_parts(class, value),
    };
    Some(
        read.map(|parts| (class, parts))
            .map_err(|_| format!("a `{class}` whose slots hold what it never writes")),
    )
}

/// A fresh instance of the `Core` value class `class` holding `parts`, its record's fields in
/// order, which the caller owns.
///
/// # Errors
///
/// Where `class` does not cross, `parts` is not its record, or the fields make no value of it.
pub fn built(class: &str, parts: Vec<Part>) -> Result<Value, String> {
    let refused = || format!("a `{class}` record whose fields make no `{class}`");
    match class {
        "Core\\Uuid" => crate::uuid::ext_built(&parts),
        "Core\\BigInt" => crate::bigint::ext_built(&parts),
        "Core\\Uri" => crate::uri::ext_built(&parts),
        "Core\\Crypto\\PublicKey" => crate::crypto::ext_built(&parts),
        _ if CLASSES.contains(&class) => crate::time::ext_built(class, &parts),
        _ => return Err(format!("a `{class}` does not cross")),
    }
    .ok_or_else(refused)
}

/// The descriptor of every resource class a guest has returned an instance of, by full name, as
/// its address. One is made per name and kept for the process, so the list grows with the names
/// the loaded sets declare and never with the requests served, and [`RESOURCES_MAX`] bounds it.
static RESOURCES: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());

/// The most resource class names one process makes a class for.
///
/// # Decision: the table is bounded by a constant, and is not freed at the long idle
///
/// A table is freed safely only once no instance points at it, and an instance points at its
/// table with no count. A count kept by [`resource`] and a free hook would undercount: `clone`
/// (`nvs_runtime::object::nvs_object_clone`) makes an instance without passing here, and every
/// later path that copies an object would have to remember to count. An undercount frees a table
/// a live instance still reads, which is a use-after-free. Counting at every object's allocation
/// costs the allocation path a load and a branch. Security and latency both outrank memory, so the
/// table is kept and bounded instead.
///
/// **What it spends:** one class table of one class with one slot, and its name, per entry, at most
/// [`RESOURCES_MAX`] of them for the process, whatever ran. Past the bound, a guest that returns
/// a resource of a class not made yet is an error for that call, and the classes already made go
/// on working. Every process loads the names of its configured sets alone, far below the bound,
/// so only a development process that loads more than this many different names since it started
/// reaches it, and a restart clears it.
pub const RESOURCES_MAX: usize = 1024;

/// A fresh instance of the extension resource class `class` holding `id`, the number its request
/// keeps the resource under, which the caller owns.
///
/// The class has one slot and no member a program can reach, and its instances hold a host handle
/// (`rule:security/isolate-values-cross-by-copy`): the number means something in its own request
/// only.
///
/// # Errors
///
/// Where `class` is new and the process already made a class for [`RESOURCES_MAX`] names.
pub fn resource(class: &str, id: u64) -> Result<Value, String> {
    let desc = {
        let mut known = RESOURCES.lock();
        if let Some((_, desc)) = known.iter().find(|(name, _)| name == class) {
            *desc
        } else if known.len() >= RESOURCES_MAX {
            return Err(format!(
                "This process already made {RESOURCES_MAX} extension resource classes, which is \
                 the most it allows. Restart it to use the resource class `{class}`."
            ));
        } else {
            let mut table = ClassTable::new();
            let id = table.define(class, &["id"], &[]);
            table.set_host_handle(id);
            let desc = Box::leak(Box::new(table)).desc(id) as usize;
            known.push((class.to_owned(), desc));
            desc
        }
    };
    #[expect(
        unsafe_code,
        reason = "the descriptor is owned by a table leaked for the process, so it outlives every \
                  instance made from it"
    )]
    let object = unsafe { NvsObj::new(desc as *const ClassDesc) };
    object.set_field(0, Value::uint(id));
    Ok(Value::object(object))
}

/// The class and the number of the extension resource `value` is, or `None` where `value` is not
/// one [`resource`] made.
#[must_use]
pub fn resource_of(value: Value) -> Option<(String, u64)> {
    let object = value.obj_ptr()?;
    #[expect(
        unsafe_code,
        reason = "the value argument owns a reference to a live allocation for the length of this call"
    )]
    let found = unsafe { NvsObj::class_of(object) } as usize;
    let known = RESOURCES.lock();
    let (class, _) = known.iter().find(|(_, desc)| *desc == found)?;
    #[expect(
        unsafe_code,
        reason = "the same live allocation, read without taking a reference"
    )]
    let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(object) });
    Some((class.clone(), object.field(0).as_uint()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Releases the one reference to `value` the test owns.
    #[expect(
        unsafe_code,
        reason = "each caller owns the one reference `resource` made, and reads it no more"
    )]
    fn released(value: Value) {
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// The one test in this crate that makes a resource class, so it alone fills the table.
    ///
    /// Under Miri, making a thousand class tables takes longer than a test may run, so the table
    /// starts with all but a few of its entries already taken by names no step here reads, and the
    /// few left are made through [`resource`]. The bound, the error past it and a made class
    /// working at the bound are the same checks either way.
    #[test]
    fn the_resource_classes_stop_at_their_bound_and_the_made_ones_keep_working() {
        let made = if cfg!(miri) { 8 } else { RESOURCES_MAX };
        RESOURCES
            .lock()
            .extend((made..RESOURCES_MAX).map(|index| (format!("Shop\\Taken{index}"), 0)));
        for index in 0..made {
            let made = resource(&format!("Shop\\Thing{index}"), 7).expect("under the bound");
            assert_eq!(resource_of(made), Some((format!("Shop\\Thing{index}"), 7)));
            released(made);
        }
        let refused = resource("Shop\\OneMore", 1).expect_err("past the bound");
        assert!(refused.contains("Shop\\OneMore"), "{refused}");
        let again = resource("Shop\\Thing0", 9).expect("a class already made");
        assert_eq!(resource_of(again), Some(("Shop\\Thing0".to_owned(), 9)));
        released(again);
        // A resource means something in its own request only, so no copy takes it to another one.
        let held = resource("Shop\\Thing0", 9).expect("a class already made");
        let refused = nvs_runtime::copy_graph_to(held, &nvs_runtime::Receiving::nothing())
            .expect_err("a resource is not copied");
        assert!(refused.to_string().contains("Shop\\Thing0"), "{refused}");
        let held = resource("Shop\\Thing0", 9).expect("a class already made");
        let refused = nvs_runtime::encode(held).expect_err("a resource is not written as bytes");
        assert!(refused.to_string().contains("Shop\\Thing0"), "{refused}");
        let count = RESOURCES.lock().len();
        assert_eq!(count, RESOURCES_MAX);
    }
}
