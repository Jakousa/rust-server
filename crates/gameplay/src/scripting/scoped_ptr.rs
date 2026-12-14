//! Scoped non-owning mutable pointer wrapper for synchronous host-call contexts.
//!
//! Wasmtime's `Store<HostContext>` requires a `'static` context type, which prevents
//! storing `&'a mut T` directly in `HostContext`. [`ScopedPtr<T>`] bridges this gap
//! by erasing the borrow lifetime into an `Option<NonNull<T>>` while preserving
//! Rust's aliasing rules (`&self` -> `&T`, `&mut self` -> `&mut T`) and disabling
//! `Copy`/`Clone` so no duplicate mutable aliases can exist.

use std::marker::PhantomData;
use std::ptr::NonNull;

/// Non-owning, non-`Copy`, non-`Clone` pointer wrapper for a host resource
/// borrowed for the duration of a single synchronous WASM invocation.
///
/// # Safety Invariants
/// 1. **Scoped Lifetime**: When constructed from `Some(&mut T)` or `&mut T`, the
///    pointee MUST remain alive, at a stable address, and exclusively owned by
///    the caller for the entire lifetime of this `ScopedPtr<T>` (or until
///    [`ScopedPtr::clear`] is called).
/// 2. **Aliasing Exclusivity**: `ScopedPtr<T>` does not implement `Copy` or
///    `Clone`, ensuring at most one handle exists for the underlying `&mut T`.
///    - [`ScopedPtr::as_ref`] borrows `&self` and yields `Option<&T>`.
///    - [`ScopedPtr::as_mut`] borrows `&mut self` and yields `Option<&mut T>`.
///      Rust's borrow checker statically prevents overlapping `&T` and `&mut T`
///      references through the same `ScopedPtr<T>`.
/// 3. **Synchronous Access**: Implementing `Send` allows `HostContext` to live
///    inside `wasmtime::Store<HostContext>`, provided the store is not accessed
///    concurrently from multiple threads while a `ScopedPtr<T>` is active.
pub struct ScopedPtr<T> {
    ptr: Option<NonNull<T>>,
    _marker: PhantomData<*mut T>,
}

// SAFETY: `ScopedPtr<T>` is a scoped handle to a `&mut T` passed into a
// synchronous `WasmRuntime` invocation. When `T: Send`, moving `ScopedPtr<T>`
// across threads between sequential steps is sound provided the pointee
// outlives the `ScopedPtr<T>` and is not accessed concurrently while active.
unsafe impl<T: Send> Send for ScopedPtr<T> {}

impl<T> ScopedPtr<T> {
    /// Creates an empty (null) [`ScopedPtr`].
    #[must_use]
    pub const fn null() -> Self {
        Self {
            ptr: None,
            _marker: PhantomData,
        }
    }

    /// Creates a [`ScopedPtr`] from an optional mutable reference.
    #[must_use]
    pub fn new(target: Option<&mut T>) -> Self {
        Self {
            ptr: target.map(NonNull::from),
            _marker: PhantomData,
        }
    }

    /// Creates a [`ScopedPtr`] bound to a mutable reference.
    #[must_use]
    pub fn from_mut(target: &mut T) -> Self {
        Self {
            ptr: Some(NonNull::from(target)),
            _marker: PhantomData,
        }
    }

    /// Returns `true` if this pointer is null/unset.
    #[must_use]
    pub const fn is_null(&self) -> bool {
        self.ptr.is_none()
    }

    /// Clears the pointer so subsequent borrows return `None`.
    pub fn clear(&mut self) {
        self.ptr = None;
    }

    /// Returns a shared reference to the pointee, or `None` if null.
    #[must_use]
    pub fn as_ref(&self) -> Option<&T> {
        self.ptr.map(|ptr| {
            // SAFETY: By Invariant 1, `ptr` originated from a valid `&mut T`
            // that outlives this `ScopedPtr<T>`. By Invariant 2, borrowing
            // `&self` guarantees no `&mut T` from `as_mut` is active.
            unsafe { ptr.as_ref() }
        })
    }

    /// Returns an exclusive mutable reference to the pointee, or `None` if null.
    #[must_use]
    pub fn as_mut(&mut self) -> Option<&mut T> {
        self.ptr.map(|mut ptr| {
            // SAFETY: By Invariant 1, `ptr` originated from a valid `&mut T`
            // that outlives this `ScopedPtr<T>`. By Invariant 2, borrowing
            // `&mut self` guarantees exclusive access with no active aliases.
            unsafe { ptr.as_mut() }
        })
    }
}

impl<T> Default for ScopedPtr<T> {
    fn default() -> Self {
        Self::null()
    }
}

#[cfg(test)]
mod tests {
    use super::ScopedPtr;

    #[test]
    fn null_pointer_returns_none() {
        let mut null_ptr = ScopedPtr::<i32>::null();
        assert!(null_ptr.is_null());
        assert!(null_ptr.as_ref().is_none());
        assert!(null_ptr.as_mut().is_none());

        let mut opt_none = ScopedPtr::<i32>::new(None);
        assert!(opt_none.is_null());
        assert!(opt_none.as_ref().is_none());
        assert!(opt_none.as_mut().is_none());
    }

    #[test]
    fn valid_shared_borrow() {
        let mut value = 42_i32;
        let ptr = ScopedPtr::from_mut(&mut value);
        assert!(!ptr.is_null());

        let r1 = ptr.as_ref().expect("expected shared ref");
        let r2 = ptr.as_ref().expect("expected second shared ref");
        assert_eq!(*r1, 42);
        assert_eq!(*r2, 42);
    }

    #[test]
    fn mutable_borrow_and_mutation() {
        let mut value = String::from("hello");
        {
            let mut ptr = ScopedPtr::from_mut(&mut value);
            let s = ptr.as_mut().expect("expected mutable ref");
            s.push_str(", miri");
            assert_eq!(ptr.as_ref().map(String::as_str), Some("hello, miri"));
        }
        assert_eq!(value, "hello, miri");
    }

    #[test]
    fn drop_and_reborrow_sequence() {
        let mut data = vec![1, 2, 3];
        let mut ptr = ScopedPtr::new(Some(&mut data));

        // First mutable borrow, then drop.
        if let Some(v) = ptr.as_mut() {
            v.push(4);
        }

        // Shared borrow after mutable borrow ends.
        assert_eq!(ptr.as_ref().map(Vec::len), Some(4));

        // Second mutable borrow after shared borrow ends.
        if let Some(v) = ptr.as_mut() {
            v[0] = 99;
        }
        assert_eq!(ptr.as_ref().map(|v| v[0]), Some(99));

        // Clearing revokes access.
        ptr.clear();
        assert!(ptr.is_null());
        assert!(ptr.as_ref().is_none());
        assert!(ptr.as_mut().is_none());

        // Original owner can access `data` again after `ptr` is no longer used.
        assert_eq!(data, vec![99, 2, 3, 4]);
    }

    #[test]
    fn scoped_lifetime_and_disjoint_fields() {
        struct Pair {
            a: ScopedPtr<Vec<i32>>,
            b: ScopedPtr<String>,
        }

        fn assert_send<T: Send>() {}
        assert_send::<ScopedPtr<Vec<i32>>>();
        assert_send::<Pair>();

        let mut vec = vec![10, 20];
        let mut text = String::from("ok");
        {
            let mut pair = Pair {
                a: ScopedPtr::from_mut(&mut vec),
                b: ScopedPtr::from_mut(&mut text),
            };
            let a_ref = pair.a.as_mut().expect("a should be present");
            let b_ref = pair.b.as_mut().expect("b should be present");
            a_ref.push(30);
            b_ref.push('!');
        }

        assert_eq!(vec, vec![10, 20, 30]);
        assert_eq!(text, "ok!");
    }
}
