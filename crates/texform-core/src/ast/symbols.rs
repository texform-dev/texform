//! Shared spellings and compact transform summaries for AST identifiers.

/// Index into the package-independent table of builtin names and ASCII control symbols.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SymbolId(u16);

impl SymbolId {
    pub const COUNT: usize = texform_knowledge::builtin::SYMBOL_NAMES.len();

    pub fn lookup(name: &str) -> Option<Self> {
        if let [byte] = *name.as_bytes() {
            return Some(Self(u16::from(byte)));
        }
        static IDS: std::sync::LazyLock<rustc_hash::FxHashMap<&'static str, SymbolId>> =
            std::sync::LazyLock::new(|| {
                texform_knowledge::builtin::SYMBOL_NAMES
                    .iter()
                    .enumerate()
                    .map(|(i, &name)| (name, SymbolId(i as u16)))
                    .collect()
            });
        IDS.get(name).copied()
    }

    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Builtin names borrow a shared spelling. Runtime names own their text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeName(NameRepr);

#[derive(Clone, Debug, PartialEq, Eq)]
enum NameRepr {
    Builtin(SymbolId),
    Custom(Box<str>),
}

impl NodeName {
    pub(crate) fn from_catalog(spelling: &str, symbol: Option<SymbolId>) -> Self {
        Self(match symbol {
            Some(id) => NameRepr::Builtin(id),
            None => NameRepr::Custom(spelling.into()),
        })
    }

    pub fn symbol(&self) -> Option<SymbolId> {
        match self.0 {
            NameRepr::Builtin(id) => Some(id),
            NameRepr::Custom(_) => None,
        }
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            NameRepr::Builtin(id) => texform_knowledge::builtin::SYMBOL_NAMES[id.index()],
            NameRepr::Custom(name) => name,
        }
    }
}
impl From<&str> for NodeName {
    fn from(name: &str) -> Self {
        Self::from_catalog(name, SymbolId::lookup(name))
    }
}
impl From<String> for NodeName {
    fn from(name: String) -> Self {
        Self::from(name.as_str())
    }
}
impl std::ops::Deref for NodeName {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}
impl std::fmt::Display for NodeName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
impl PartialEq<&str> for NodeName {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}
impl PartialEq<str> for NodeName {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}
impl PartialEq<String> for NodeName {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other
    }
}

/// Conservative membership summary. IDs sharing the low eight bits share a bit.
#[derive(Clone, Copy, Default, Debug)]
pub struct SymbolSet([u64; 4]);

impl SymbolSet {
    pub fn insert(&mut self, id: SymbolId) {
        self.0[(id.index() >> 6) & 3] |= 1 << (id.index() & 63);
    }
    pub fn intersects(&self, other: &Self) -> bool {
        self.0.iter().zip(other.0).any(|(a, b)| a & b != 0)
    }
}
