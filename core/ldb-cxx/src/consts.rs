//! Constants: container kinds, view problems, and the fixed bounds of the
//! DIE walks and traversals.
//!
//! Every constant is written as a literal (Aeneas turns a `const` defined by
//! arithmetic into a fallible value).

// DWARF expression opcodes accepted in a `DW_AT_data_member_location` block.
pub const DW_OP_plus_uconst: u8 = 0x23;
pub const DW_OP_constu: u8 = 0x10;
pub const DW_OP_plus: u8 = 0x22;

// ---------------------------------------------------------------------------
// Kinds (`Shape::kind`, `View::kind`)

pub const KIND_NONE: u8 = 0;
/// `std::vector<T>` (not `bool`): contiguous, `_M_start`/`_M_finish`/
/// `_M_end_of_storage`.
pub const KIND_VECTOR: u8 = 1;
/// `std::vector<bool>`: bit iterators over `unsigned long` words.
pub const KIND_VECBOOL: u8 = 2;
/// `std::basic_string<C>` (`std::__cxx11`), small-string optimised.
pub const KIND_STRING: u8 = 3;
/// `std::basic_string_view<C>`.
pub const KIND_STRVIEW: u8 = 4;
/// `std::array<T, N>`.
pub const KIND_ARRAY: u8 = 5;
/// `std::span<T, E>`.
pub const KIND_SPAN: u8 = 6;
/// `std::list<T>` (`std::__cxx11`): circular, doubly linked, with a size.
pub const KIND_LIST: u8 = 7;
/// `std::forward_list<T>`: singly linked, null-terminated, no size.
pub const KIND_FLIST: u8 = 8;
/// `std::deque<T>`: a map of fixed-size buffers.
pub const KIND_DEQUE: u8 = 9;
/// `std::map`, `std::multimap`, `std::set`, `std::multiset` (`_Rb_tree`).
pub const KIND_MAP: u8 = 10;
pub const KIND_MULTIMAP: u8 = 11;
pub const KIND_SET: u8 = 12;
pub const KIND_MULTISET: u8 = 13;
/// The unordered containers (`_Hashtable`): a singly linked list of all
/// nodes from `_M_before_begin`.
pub const KIND_UMAP: u8 = 14;
pub const KIND_UMULTIMAP: u8 = 15;
pub const KIND_USET: u8 = 16;
pub const KIND_UMULTISET: u8 = 17;
/// `std::unique_ptr<T, D>`.
pub const KIND_UNIQUE: u8 = 18;
/// `std::shared_ptr<T>`, `std::weak_ptr<T>`.
pub const KIND_SHARED: u8 = 19;
pub const KIND_WEAK: u8 = 20;
/// `std::optional<T>`.
pub const KIND_OPTIONAL: u8 = 21;
/// `std::tuple<T...>`.
pub const KIND_TUPLE: u8 = 22;
/// `std::variant<T...>`.
pub const KIND_VARIANT: u8 = 23;
/// `std::function<R(A...)>`.
pub const KIND_FUNCTION: u8 = 24;
/// `std::atomic<T>`.
pub const KIND_ATOMIC: u8 = 25;
/// `std::pair<T, U>`: shown as gdb shows it, `{first = .., second = ..}`
/// (without the empty `__pair_base`).
pub const KIND_PAIR: u8 = 26;

// ---------------------------------------------------------------------------
// Problems (`View::problem`, `Event::Bad::what`)

pub const PR_NONE: u8 = 0;
/// Pointers out of order (`finish < start`, a deque node before the map).
pub const PR_ORDER: u8 = 1;
/// A byte span that is not a whole number of elements.
pub const PR_ALIGN: u8 = 2;
/// A length above the capacity.
pub const PR_CAPACITY: u8 = 3;
/// A null data pointer with a nonzero length.
pub const PR_NULL: u8 = 4;
/// A negative or inconsistent reference count.
pub const PR_REFCOUNT: u8 = 5;
/// A variant index beyond the alternatives.
pub const PR_INDEX: u8 = 6;
/// A `bool` flag that is neither 0 nor 1.
pub const PR_FLAG: u8 = 7;
/// A field of the container itself could not be read.
pub const PR_UNREADABLE: u8 = 8;
/// The element size is unknown (the caller passed 0).
pub const PR_ELEMENT: u8 = 9;
/// A node link that is null, misaligned, non-canonical or unreadable.
pub const PR_LINK: u8 = 10;
/// The traversal found more or fewer elements than the stored size.
pub const PR_SIZE: u8 = 11;
/// The node links loop.
pub const PR_CYCLE: u8 = 12;
/// A tree walk deeper than any valid red-black tree.
pub const PR_DEPTH: u8 = 13;
/// The traversal ran out of fuel (`MAX_VISITS`).
pub const PR_LIMIT: u8 = 14;
/// A length too large to be real (more bytes than an address space).
pub const PR_LENGTH: u8 = 15;

// ---------------------------------------------------------------------------
// Bounds

/// typedef/qualifier hops followed by `dies::strip`.
pub const MAX_HOPS: u32 = 64;
/// Children read per walk over one entry's children.
pub const MAX_CHILDREN: u32 = 65536;
/// Entries read by one field search (`find::field`).
pub const FIND_FUEL: u32 = 16384;
/// Nesting of bases and anonymous members searched by `find::field`.
pub const MAX_NEST: usize = 8;
/// Alternatives of a variant, elements of a tuple, counted at most.
pub const MAX_ALTS: u64 = 4096;
/// Fields a view reads before its summary.
pub const NF: usize = 10;
/// Node visits (and index skips) of one traversal.
pub const MAX_VISITS: u64 = 16777216;
/// Steps of one walk up or down a red-black tree: the height of a valid
/// tree of fewer than 2^64 nodes is below 128.
pub const MAX_WALK: u32 = 128;
/// Largest byte span a container may claim: 2^48, the x86-64 user and
/// kernel halves together.
pub const MAX_SPAN: u64 = 281474976710656;
/// Bytes of a deque buffer (`_GLIBCXX_DEQUE_BUF_SIZE`).
pub const DEQUE_BUF: u64 = 512;
/// Bytes of a basic_string's local buffer.
pub const SSO_BYTES: u64 = 16;
