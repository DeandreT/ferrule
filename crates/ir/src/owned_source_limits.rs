/// Host-selected ceilings for owned-source metadata. The interpreter uses
/// [`Default`] when no policy is supplied; generated mappings take an explicit
/// policy. Zero is a valid ceiling. Each runtime checks its own derived storage
/// bounds before allocating, so a representable ceiling can still cause overflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnedSourceLimits {
    /// The primary root plus all declared secondary roots, including unused ones.
    pub max_roots: usize,
    /// Maximum active frame depth.
    pub max_active_frames: usize,
    /// Maximum segments in an owned path.
    pub max_path_segments: usize,
    /// UTF-8 metadata payload bytes, independent of fixed metadata slots.
    pub max_metadata_bytes: usize,
    /// Maximum contexts a source walk may produce.
    pub max_walk_contexts: usize,
}

impl Default for OwnedSourceLimits {
    fn default() -> Self {
        Self {
            max_roots: 4_096,
            max_active_frames: 256,
            max_path_segments: 256,
            max_metadata_bytes: 16 * 1024 * 1024,
            max_walk_contexts: 1_000_000,
        }
    }
}

/// Units charged by owned-source admission and traversal. Fixed metadata
/// slots have a derived bound, independent of the UTF-8 payload byte limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnedSourceLimitKind {
    Roots,
    Frames,
    PathSegments,
    MetadataBytes,
    WalkContexts,
    MetadataSlots,
}

impl OwnedSourceLimitKind {
    /// The resource name used in interpreter limit errors.
    pub const fn resource_name(self) -> &'static str {
        match self {
            Self::Roots => "root entries",
            Self::Frames => "frame depth",
            Self::PathSegments => "path segments",
            Self::MetadataBytes => "metadata bytes",
            Self::WalkContexts => "walk contexts",
            Self::MetadataSlots => "derived metadata slots",
        }
    }
}
