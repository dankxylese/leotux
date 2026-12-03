//! What kind of instruction stores through a buffer view, for the card
//! census (T008): the untyped `buffer_store_dword` family the journal is
//! conditionally cleared for, against the stores it must leave whole.
//!
//! The classification mirrors the arm of `Lower::buffer` that admits a
//! buffer access: the `(typed, count)` match on the name's suffix, and the
//! atomic and byte/short matches above it. [`store_class`] is the single
//! place that names a class; `tests::every_accepted_store_name_is_classified`
//! takes its candidate set from those arms and fails when one is
//! unclassified, so a store added to the lowering cannot leave the census
//! behind — and one this table cannot name stops the build rather than
//! going quiet as `OTHER`.
//!
//! Three readers: `emit::HostShader::stored_views` names a class per store
//! instruction, the shader cache carries a view's class and site count in an
//! entry's last section, and `draw::may_write` still reads only the
//! `(slot, at)` pair. The entry words ([`put_views`], [`take_views`]) are
//! here rather than in the cache because the class is theirs.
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
/// This is what `HostShader::stored_views` holds. The `sites` count is the
/// journal's cost input: one atomic mark per store instruction executed, so
/// a view two instructions store through costs two marks an invocation, not
/// one.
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
/// The cache's `FORMAT` (`0x4c00_0004`) and `MAGIC` (`VSL4`) are what tell
/// this shape from the older two-word one: an old entry is refused on its
/// marker before a word of the section is read, and an old key never
/// addresses a new entry.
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

#[cfg(test)]
mod tests {
    use super::{StoreClass, StoredView, Views, merge_views, put_views, store_class, take_views};

    /// The translator's own source: the class table must not drift from the
    /// arm of `Lower::buffer` that admits a buffer access.
    const LOWER: &str = include_str!("lower.rs");

    fn view(slot: u8, at: Option<u32>, class: StoreClass, sites: u16) -> StoredView {
        StoredView {
            slot,
            at,
            class,
            sites,
        }
    }

    /// The quoted literals of `text`, in order. (The region this reads holds
    /// no escaped quote.)
    fn quoted(text: &str) -> Vec<&str> {
        text.split('"').skip(1).step_by(2).collect()
    }

    /// The part of `Lower::buffer` that classifies an access: from the store
    /// test to the address operand that follows the `(typed, count)` match.
    fn lower_classification() -> &'static str {
        let from = LOWER
            .find("let store = name.starts_with(\"buffer_store_\");")
            .expect("Lower::buffer's store test");
        let to = LOWER
            .find("let Operand::Vector { reg: areg, .. } = *addr else {")
            .expect("the address operand after Lower::buffer's classification");
        &LOWER[from..to]
    }

    /// `text` from `start` up to the next `end`, panicking with the anchor
    /// that went missing: a lowering rewritten around these markers fails
    /// loudly rather than leaving a test that reads nothing.
    fn slice(text: &'static str, start: &str, end: &str) -> &'static str {
        let from = text
            .find(start)
            .unwrap_or_else(|| panic!("the lowering no longer holds {start:?}"));
        let rest = &text[from..];
        let to = rest
            .find(end)
            .unwrap_or_else(|| panic!("the lowering no longer holds {end:?} after {start:?}"));
        &rest[..to]
    }

    /// Every store name `Lower::buffer` admits, read off its own match arms
    /// rather than listed here: the atomics, the byte/short narrow pair, and
    /// the `(typed, count)` widths composed with the `buffer_store_` prefix
    /// the lowering strips them from.
    ///
    /// The point is the direction: an arm added to the lowering appears in
    /// this set without anyone editing this file, and `store_class` must
    /// classify it. A list written here would stay silent about it.
    fn lowering_store_arms() -> Vec<String> {
        let region = lower_classification();
        // `name.strip_prefix("buffer_atomic_")` … `Some(_) => return Err`.
        let atomics = slice(
            region,
            "name.strip_prefix(\"buffer_atomic_\")",
            "Some(_) => return Err(name),",
        );
        // `let narrow = match name { "buffer_load_ubyte" | "buffer_store_byte" …`
        let narrow = slice(region, "let narrow = match name {", "let d16 =");
        // `let (typed, count) = match plain` … the widths it admits.
        let widths = slice(region, "let (typed, count) = match plain", "_ => return Err(name),");

        let mut names = Vec::new();
        // The atomic region opens with its own prefix literal; the rest are
        // the operations.
        for op in quoted(atomics).into_iter().skip(1) {
            names.push(format!("buffer_atomic_{op}"));
        }
        for name in quoted(narrow) {
            if name.starts_with("buffer_store_") {
                names.push(name.to_owned());
            }
        }
        assert!(
            quoted(widths).contains(&"buffer_store_"),
            "the lowering no longer composes a store from the widths below"
        );
        for width in quoted(widths) {
            // The three strip prefixes end in `_`; a width never does.
            if !width.ends_with('_') {
                names.push(format!("buffer_store_{width}"));
            }
        }
        names
    }

    /// The names the class table is expected to cover, composed the way the
    /// lowering composes them: its literal arms, so no `_format_d16_`
    /// spelling here (the lowering strips that prefix; the d16 pair is
    /// composed in the test instead). This is the *reverse* direction only:
    /// it catches an arm deleted from the lowering, which a set derived from
    /// those arms cannot see. What the lowering accepts is
    /// [`lowering_store_arms`]'s answer, not this list.
    fn known_store_arms() -> Vec<String> {
        let mut names = Vec::new();
        for width in ["dword", "dwordx2", "dwordx3", "dwordx4"] {
            names.push(format!("buffer_store_{width}"));
        }
        for format in ["format_x", "format_xy", "format_xyz", "format_xyzw"] {
            names.push(format!("buffer_store_{format}"));
        }
        for narrow in ["byte", "short"] {
            names.push(format!("buffer_store_{narrow}"));
        }
        for op in [
            "add", "and", "or", "xor", "smin", "smax", "umin", "umax", "swap", "cmpswap",
        ] {
            names.push(format!("buffer_atomic_{op}"));
        }
        names
    }

    /// Every store `Lower::buffer` accepts is classified, and every name the
    /// classification claims is still an arm of the lowering.
    ///
    /// The accepted set is read off the lowering's arms, so an arm added
    /// there — a width, a narrow spelling, an atomic — reaches
    /// `store_class` without this file changing, and an unclassifiable one
    /// (a new width it does not name) leaves this RED rather than a census
    /// that silently calls the new store `OTHER`. The d16 spelling the
    /// lowering strips before its own match is composed here as well, and
    /// must carry the plain spelling's class.
    #[test]
    fn every_accepted_store_name_is_classified() {
        let accepted = lowering_store_arms();
        for name in &accepted {
            let class = store_class(name).unwrap_or_else(|| {
                panic!("{name} is accepted by Lower::buffer and not classified")
            });
            assert_ne!(
                class,
                StoreClass::OTHER,
                "{name} is accepted and must have a class"
            );
        }
        // The reverse direction: a name the table covers must still have an
        // arm behind it. Exact membership, not a substring: `format_x` is
        // not an arm just because `format_xyzw` is.
        for name in known_store_arms() {
            assert!(
                accepted.contains(&name),
                "{name}'s arm is gone from Lower::buffer"
            );
        }
        // The `_format_d16_` spelling the lowering strips: both spellings
        // are one class, and neither may be `OTHER`.
        for name in accepted
            .iter()
            .filter(|name| name.starts_with("buffer_store_format_"))
        {
            let d16 = name.replace("format_", "format_d16_");
            let class =
                store_class(&d16).unwrap_or_else(|| panic!("{d16} is accepted and not classified"));
            assert_ne!(class, StoreClass::OTHER, "{d16} must have a class");
            assert_eq!(Some(class), store_class(name), "{d16} and {name}");
        }
    }

    /// The one class the journal may narrow a compare to is the untyped
    /// dword family, exactly; every class the lowering also admits is not.
    #[test]
    fn the_dword_family_is_the_only_covered_class() {
        for width in ["dword", "dwordx2", "dwordx3", "dwordx4"] {
            let class = store_class(&format!("buffer_store_{width}")).expect("dword");
            assert_eq!(class, StoreClass::DWORD, "{width}");
            assert!(class.covered(), "{width}");
        }
        for name in [
            "buffer_store_byte",
            "buffer_store_short",
            "buffer_store_format_x",
            "buffer_store_format_xyzw",
            "buffer_store_format_d16_x",
            "buffer_atomic_cmpswap",
            "tbuffer_store_format_xy",
        ] {
            let class = store_class(name).unwrap_or_else(|| panic!("{name}"));
            assert!(!class.covered(), "{name} must not be covered ({class:?})");
        }
        assert_eq!(store_class("buffer_store_byte"), Some(StoreClass::NARROW));
        assert_eq!(
            store_class("buffer_store_format_d16_xyz"),
            Some(StoreClass::TYPED)
        );
        assert_eq!(store_class("buffer_atomic_add"), Some(StoreClass::ATOMIC));
    }

    /// A name the table does not know is `OTHER`, never `DWORD`; a load is
    /// no store at all.
    #[test]
    fn an_unknown_store_is_other_and_a_load_is_no_store() {
        for name in [
            "buffer_store_qword",
            "buffer_store_dwordx8",
            "buffer_store_format_xyzwv",
            "buffer_atomic_inc",
            "tbuffer_store_dword",
        ] {
            let class = store_class(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(class, StoreClass::OTHER, "{name}");
            assert!(!class.covered(), "{name}");
        }
        for name in [
            "buffer_load_dword",
            "buffer_load_format_xy",
            "tbuffer_load_format_xyzw",
            "s_load_dwordx4",
            "global_store_dword",
        ] {
            assert_eq!(
                store_class(name),
                None,
                "{name} stores nothing through a view"
            );
        }
    }

    /// The MTBUF stores the classification names are the ones the lowering
    /// refuses: no program that reaches the census can contain one, and the
    /// guard that refuses them is still in place.
    #[test]
    fn tbuffer_stores_are_classified_but_refused_by_the_lowering() {
        let class = store_class("tbuffer_store_format_xy").expect("named");
        assert_eq!(class, StoreClass::TYPED);
        assert!(!class.covered());
        assert!(
            LOWER.contains("format.is_some() && !name.starts_with(\"tbuffer_load_format_\")"),
            "the guard that refuses every MTBUF store is gone"
        );
    }

    /// Two stores through one descriptor meet before anything is deduped:
    /// their classes union and their sites add, so a caller cannot see a
    /// `DWORD` and miss the atomic beside it, and two marks are not counted
    /// as one.
    #[test]
    fn two_stores_through_one_view_merge_before_dedup() {
        let merged = merge_views(vec![
            view(2, Some(8), StoreClass::ATOMIC, 1),
            view(0, Some(4), StoreClass::DWORD, 1),
            view(0, Some(4), StoreClass::DWORD, 2),
            view(0, None, StoreClass::TYPED, 1),
        ]);
        assert_eq!(
            merged,
            vec![
                view(0, None, StoreClass::TYPED, 1),
                view(0, Some(4), StoreClass::DWORD, 3),
                view(2, Some(8), StoreClass::ATOMIC, 1),
            ]
        );
        assert!(merged[1].class.covered());
        let mixed = merge_views(vec![
            view(0, Some(4), StoreClass::DWORD, 1),
            view(0, Some(4), StoreClass::ATOMIC, 1),
        ]);
        assert_eq!(mixed.len(), 1);
        assert_eq!(mixed[0].class, StoreClass::DWORD.or(StoreClass::ATOMIC));
        assert!(!mixed[0].class.covered());
        // A program with more store instructions than the count holds
        // saturates rather than wrapping to a cheap view.
        let full = merge_views(vec![
            view(0, Some(4), StoreClass::DWORD, u16::MAX),
            view(0, Some(4), StoreClass::DWORD, 1),
        ]);
        assert_eq!(full[0].sites, u16::MAX);
    }

    /// The words a view takes, in order: slot, the descriptor's dword, the
    /// class bits, the sites. The class is the *third* word of a view —
    /// index 3 of a section, where index 2 is the `at` word — so a
    /// corruption control on the class must zero index 3, and zeroing it
    /// reads back as `NONE` with every other field where it was.
    #[test]
    fn a_views_words_are_slot_descriptor_class_sites() {
        let mut words = Vec::new();
        put_views(
            &Views::Known(vec![
                view(2, None, StoreClass::DWORD, 1),
                view(4, Some(8), StoreClass::DWORD.or(StoreClass::ATOMIC), 2),
            ]),
            &mut words,
        );
        assert_eq!(
            words,
            [
                2,
                2,
                u32::MAX,
                u32::from(StoreClass::DWORD.bits()),
                1,
                4,
                8,
                u32::from(StoreClass::DWORD.or(StoreClass::ATOMIC).bits()),
                2,
            ],
            "count, then (slot, at, class, sites) a view"
        );
        // Index 3, not 2: view 0's class word.
        let mut zeroed = words.clone();
        zeroed[3] = 0;
        let mut section = zeroed.as_slice();
        assert_eq!(
            take_views(&mut section),
            Some(Views::Known(vec![
                view(2, None, StoreClass::NONE, 1),
                view(4, Some(8), StoreClass::DWORD.or(StoreClass::ATOMIC), 2),
            ]))
        );
        assert!(section.is_empty(), "the section took exactly its words");
    }

    /// The section a cache entry will hold reads back exactly, both shapes,
    /// and takes exactly the words it used.
    #[test]
    fn views_round_trip_through_their_words() {
        let views = vec![
            view(0, None, StoreClass::NONE, 0),
            view(3, Some(12), StoreClass::DWORD, 2),
            view(7, Some(0), StoreClass::DWORD.or(StoreClass::ATOMIC), 5),
        ];
        let mut words = Vec::new();
        put_views(&Views::Known(views.clone()), &mut words);
        assert_eq!(words.len(), 1 + 4 * views.len());
        let mut taken = words.as_slice();
        assert_eq!(take_views(&mut taken), Some(Views::Known(views)));
        assert!(taken.is_empty(), "the section took exactly its words");

        let mut words = Vec::new();
        put_views(&Views::Unknown, &mut words);
        assert_eq!(words, [u32::MAX]);
        let mut taken = words.as_slice();
        assert_eq!(take_views(&mut taken), Some(Views::Unknown));
        assert!(taken.is_empty());
    }

    /// `0x4c00_0003` wrote two words a view (slot and dword) and no class.
    /// Read as four, it must be refused: never decoded with a class the entry
    /// does not hold, and never with `DWORD`.
    #[test]
    fn an_older_section_without_class_words_is_refused() {
        // One view of the old shape, and two.
        for old in [vec![1u32, 0, 8], vec![2u32, 0, 8, 1, 16]] {
            let mut words = old.as_slice();
            assert_eq!(take_views(&mut words), None, "{old:?}");
        }
        // An empty old section is no views, which is the one shape in which
        // two words a view and four cannot be told apart.
        let empty = [0u32];
        let mut words = empty.as_slice();
        assert_eq!(take_views(&mut words), Some(Views::Known(Vec::new())));
    }

    /// A class the entry does not name is refused, and the class a missing
    /// value reads as is `NONE`, which is never covered.
    #[test]
    fn a_missing_class_is_none_and_never_dword() {
        assert_eq!(StoreClass::default(), StoreClass::NONE);
        assert_eq!(StoreClass::from_bits(0), Some(StoreClass::NONE));
        assert!(!StoreClass::default().covered());
        assert!(StoreClass::from_bits(0x80).is_none());
        assert_eq!(
            StoreClass::from_bits(0x1f).map(StoreClass::bits),
            Some(0x1f)
        );
        // A word of unknown bits inside a section refuses the section.
        let classed = [1u32, 0, u32::MAX, 0x80, 1];
        let mut words = classed.as_slice();
        assert_eq!(take_views(&mut words), None);
    }
}
