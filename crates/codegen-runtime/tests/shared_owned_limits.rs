use codegen_runtime::{DeclaredNamedSourceRoot, Instance, OwnedSourceError, SourceRoots, Value};
use ir::{OwnedSourceLimitKind, OwnedSourceLimits};

#[test]
fn shared_owned_limits_admit_exact_root_count_and_preserve_direct_precedence() {
    let primary = Instance::Scalar(Value::Null);
    let one = OwnedSourceLimits {
        max_roots: 1,
        max_active_frames: 0,
        max_path_segments: 0,
        max_metadata_bytes: 0,
        max_walk_contexts: 0,
    };
    for policy in [OwnedSourceLimits::default(), one] {
        assert!(SourceRoots::try_new(&primary, &[], policy).is_ok());
    }
    let named = [DeclaredNamedSourceRoot {
        name: "Ref",
        instance: None,
    }];
    let overflowing_walk = OwnedSourceLimits {
        max_active_frames: 2,
        max_walk_contexts: usize::MAX,
        ..one
    };
    for policy in [one, overflowing_walk] {
        assert!(matches!(
            SourceRoots::try_new(&primary, &named, policy),
            Err(OwnedSourceError::MetadataLimit {
                kind: OwnedSourceLimitKind::Roots,
                used: 1,
                requested: 1,
                max: 1,
            })
        ));
    }
    assert!(matches!(
        SourceRoots::try_new(
            &primary,
            &[],
            OwnedSourceLimits {
                max_roots: 0,
                ..one
            }
        ),
        Err(OwnedSourceError::MetadataLimit {
            kind: OwnedSourceLimitKind::Roots,
            used: 1,
            requested: 0,
            max: 0,
        })
    ));
    assert!(matches!(
        SourceRoots::try_new(
            &primary,
            &[],
            OwnedSourceLimits {
                max_roots: usize::MAX,
                ..one
            }
        ),
        Err(OwnedSourceError::MetadataArithmeticOverflow {
            kind: OwnedSourceLimitKind::MetadataSlots,
        })
    ));
}
