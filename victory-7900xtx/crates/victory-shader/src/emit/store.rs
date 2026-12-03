//! What kind of instruction stores through a buffer view, for the card
//! census (T008): the untyped `buffer_store_dword` family the journal is
//! conditionally cleared for, against the stores it must leave whole.
//!
//! The classification mirrors the arm of `Lower::buffer` that admits a
//! buffer access: the `(typed, count)` match on the name's suffix, and the
//! atomic and byte/short matches above it. [`store_class`] is the single
//! place that names a class; `tests::every_accepted_store_name_is_classified`
//! reads `lower.rs` and fails if the two drift apart, so a rule added to
//! the lowering cannot leave the census behind.
//!
//! Nothing in production reads this yet: T008a is the seam. The cache and
//! the declaration take it up next, which is why the entry words
//! ([`put_views`], [`take_views`]) are here rather than in the cache.
//!
//! [`StoreClass::DWORD`] is deliberately not the zero value. A view whose
//! class was never recorded reads as [`StoreClass::NONE`], which is never
//! covered, so no missing word, truncated section or older entry can turn
//! into a journaled piece: the fail-closed answer is the default, not the
//! answer that wins.

/// A set of store classes: a view's one class, or the union of the classes
/// of every store that names it.
///
/// A union is what a caller sees when two instructions store through one
/// descriptor, or when the eight-dword window `crate::draw::may_write`
/// searches matches a neighbour's view. A union that holds more than
/// [`StoreClass::DWORD`] is not covered: the journal would have to write the
/// other store's bytes too, and cannot know which.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct StoreClass(u8);

impl StoreClass {
    /// No store names the view (a value read from a place that held none).
    /// Never covered.
    pub const NONE: Self = Self(0);
    /// `buffer_store_dword`, `_dwordx2`, `_dwordx3`, `_dwordx4`: MUBUF,
    /// untyped, the one class T007's conditional GO names.
    pub const DWORD: Self = Self(1);
    /// `buffer_store_byte`, `buffer_store_short`: MUBUF, untyped, below a
    /// dword. The lowering performs them as two dword atomics on the dwords
    /// that hold them, so a mark that named the value's own bytes would be
    /// wrong.
    pub const NARROW: Self = Self(2);
    /// `buffer_store_format_*`, including `_format_d16_*`: typed MUBUF (the
    /// format lives in the descriptor, not the instruction), and MTBUF's
    /// `tbuffer_store_format_*`, which the lowering refuses.
    pub const TYPED: Self = Self(4);
    /// `buffer_atomic_*`: read-modify-write on a dword.
    pub const ATOMIC: Self = Self(8);
    /// A store or atomic the table does not name. Never covered: an
    /// unrecognised store is not a dword store.
    pub const OTHER: Self = Self(16);

    /// Every class this build names.
    const ALL: u8 = Self::DWORD.0 | Self::NARROW.0 | Self::TYPED.0 | Self::ATOMIC.0 | Self::OTHER.0;

    /// The bits, for a cache entry or a log line.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// The class a cache entry's word names, or `None` when it names bits
    /// this build does not know (an entry of a later format, say).
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !(Self::ALL as u32) == 0 {
            Some(Self(bits as u8))
        } else {
            None
        }
    }

    /// Every class in either set.
    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every class in `other` is in this set.
    pub const fn holds(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether the journal may narrow the compare to what a store of this
    /// class marks: exactly [`StoreClass::DWORD`] and nothing beside it.
    pub const fn covered(self) -> bool {
        self.0 == Self::DWORD.0
    }
}

impl std::fmt::Debug for StoreClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if *self == Self::NONE {
            return f.write_str("NONE");
        }
        let mut first = true;
        for (bit, name) in [
            (Self::DWORD, "DWORD"),
            (Self::NARROW, "NARROW"),
            (Self::TYPED, "TYPED"),
            (Self::ATOMIC, "ATOMIC"),
            (Self::OTHER, "OTHER"),
        ] {
            if self.holds(bit) {
                if !first {
                    f.write_str("|")?;
                }
                f.write_str(name)?;
                first = false;
            }
        }
        Ok(())
    }
}

/// A view a program's code stores through, as the host needs it: the root
/// parameter and table dword the descriptor sits at, what kind of store
/// names it, and how many instructions do.
///
/// This is what `HostShader::stored_views` holds in the step after this
/// one. The `sites` count is the journal's cost input: one atomic mark per
/// store instruction executed, so a view two instructions store through
/// costs two marks an invocation, not one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct StoredView {
    /// The root parameter the descriptor comes from.
    pub slot: u8,
    /// The descriptor's dword offset in its table; `None` for any
    /// descriptor of the parameter (an index the code computes).
    pub at: Option<u32>,
    /// Every class of store that names this view.
    pub class: StoreClass,
    /// How many store instructions of the program name it.
    pub sites: u16,
}

/// [`StoredView`]s as a program lists them: one per `(slot, at)`, its
/// classes unioned and its sites summed, in a fixed order.
///
/// The merging is not cosmetic. Two stores through one descriptor are two
/// classes and two marks at one view; leaving them as two entries would let
/// a caller that takes the first match see `DWORD` and miss the atomic
/// beside it, and would count one mark where the program executes two.
pub fn merge_views(mut views: Vec<StoredView>) -> Vec<StoredView> {
    views.sort_unstable_by_key(|v| (v.slot, v.at));
    let mut merged: Vec<StoredView> = Vec::with_capacity(views.len());
    for view in views.drain(..) {
        match merged.last_mut() {
            Some(last) if last.slot == view.slot && last.at == view.at => {
                last.class = last.class.or(view.class);
                last.sites = last.sites.saturating_add(view.sites);
            }
            _ => merged.push(view),
        }
    }
    merged
}

/// A stored-views section as read back: the views, or the code could not
/// tell (which the host takes as "every view may be written").
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Views {
    Unknown,
    Known(Vec<StoredView>),
}

/// `views` as the words a cache entry holds for them: the count (`u32::MAX`
/// for [`Views::Unknown`]), then four words a view: slot, the descriptor's
/// dword (`u32::MAX` for any), the class bits, the sites.
///
/// The entry's format is not bumped here (T008a writes no cache): the cache
/// takes this up with its `FORMAT`, and until then an entry written by this
/// function would be one the running decoder cannot read.
pub fn put_views(views: &Views, out: &mut Vec<u32>) {
    let Views::Known(views) = views else {
        out.push(u32::MAX);
        return;
    };
    out.push(views.len() as u32);
    for view in views {
        out.extend([
            u32::from(view.slot),
            view.at.unwrap_or(u32::MAX),
            u32::from(view.class.bits()),
            u32::from(view.sites),
        ]);
    }
}

/// [`put_views`] read back, and the words it used taken off `words`.
///
/// `None` when `words` do not hold one whole section: a count with too few
/// words behind it, a slot or a site count that does not fit, or class bits
/// this build does not know. A section of the older two-word shape
/// (`0x4c00_0003`: slot and dword, no class) is refused here rather than
/// read with a class defaulted: see [`StoreClass::NONE`].
pub fn take_views(words: &mut &[u32]) -> Option<Views> {
    let count = take_word(words)?;
    if count == u32::MAX {
        return Some(Views::Unknown);
    }
    let mut views = Vec::with_capacity((count as usize).min(256));
    for _ in 0..count {
        let slot = u8::try_from(take_word(words)?).ok()?;
        let at = match take_word(words)? {
            u32::MAX => None,
            at => Some(at),
        };
        let class = StoreClass::from_bits(take_word(words)?)?;
        let sites = u16::try_from(take_word(words)?).ok()?;
        views.push(StoredView {
            slot,
            at,
            class,
            sites,
        });
    }
    Some(Views::Known(views))
}

fn take_word(words: &mut &[u32]) -> Option<u32> {
    let word = *words.first()?;
    *words = &words[1..];
    Some(word)
}

/// The class of the store instruction `name`, or `None` when it stores
/// nothing through a buffer view.
///
/// The table is `Lower::buffer`'s: `buffer_store_dword`/`_dwordx2`/`_dwordx3`/
/// `_dwordx4` are untyped dwords; `buffer_store_byte`/`_short` are the
/// narrow pair the lowering makes two dword atomics of; `buffer_store_format_*`
/// (and its `_format_d16_` spelling, which the lowering strips before this
/// match) are typed; `buffer_atomic_*` are atomics; `tbuffer_store_format_*`
/// is typed as well but the lowering refuses every MTBUF store, so no
/// program that reaches the census can contain one. A store the table does
/// not name is [`StoreClass::OTHER`], never [`StoreClass::DWORD`].
pub fn store_class(name: &str) -> Option<StoreClass> {
    if let Some(rest) = name.strip_prefix("tbuffer_store_") {
        // MTBUF: the format is in the instruction. Only the format stores
        // exist, and the lowering refuses them all.
        return Some(match rest.strip_prefix("format_") {
            Some(width) => format_class(width),
            None => StoreClass::OTHER,
        });
    }
    if let Some(op) = name.strip_prefix("buffer_atomic_") {
        let atomic = matches!(
            op,
            "add" | "and" | "or" | "xor" | "smin" | "smax" | "umin" | "umax" | "swap" | "cmpswap"
        );
        return Some(if atomic {
            StoreClass::ATOMIC
        } else {
            StoreClass::OTHER
        });
    }
    let rest = name.strip_prefix("buffer_store_")?;
    Some(match rest {
        "dword" | "dwordx2" | "dwordx3" | "dwordx4" => StoreClass::DWORD,
        "byte" | "short" => StoreClass::NARROW,
        _ => match rest.strip_prefix("format_") {
            Some(width) => format_class(width),
            None => StoreClass::OTHER,
        },
    })
}

/// [`store_class`] of a format store's width, `d16_` optionally first: the
/// lowering strips `_format_d16_` to `_format_` before its own match, so
/// both spellings are one class.
fn format_class(width: &str) -> StoreClass {
    match width.strip_prefix("d16_").unwrap_or(width) {
        "x" | "xy" | "xyz" | "xyzw" => StoreClass::TYPED,
        _ => StoreClass::OTHER,
    }
}
