//! Authoritative 3D Spatial Target Query Primitives.
//!
//! Provides geometric queries against the authoritative 3D [`Octree`] and coordinate space:
//! - Point-to-point range validation.
//! - Cone / Frontal Cleave angular arc queries.
//! - Sphere / Radial Area-of-Effect queries with deterministic distance sorting.
//! - Raycast Line-of-Sight validation against Axis-Aligned Bounding Boxes (AABBs).

use crate::guid::Guid;
use crate::octree::{BoundingBox3D, Octree};

/// Unified 3D Vector primitive re-exported from `shardspan-schema`.
pub use shardspan_schema::client::Vec3;

/// Error returned when a spatial query validation fails.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpatialQueryError {
    #[error("target out of range: distance {distance} exceeds max range {max_range}")]
    TargetOutOfRange { distance: u32, max_range: u32 },
    #[error("target lies outside facing cone")]
    TargetOutsideCone,
    #[error("line of sight is blocked")]
    LineOfSightBlocked,
    #[error("invalid facing vector")]
    InvalidFacingVector,
}

/// Point-to-Point distance validation.
pub fn validate_point_range(
    from: Vec3,
    to: Vec3,
    max_range: f32,
) -> Result<f32, SpatialQueryError> {
    let dist = from.distance(&to);
    if dist <= max_range {
        Ok(dist)
    } else {
        Err(SpatialQueryError::TargetOutOfRange {
            distance: dist.round() as u32,
            max_range: max_range.round() as u32,
        })
    }
}

/// Validates whether a target lies within a frontal cone/cleave arc.
///
/// - `origin`: Initiator position.
/// - `facing`: Direction vector the initiator is facing.
/// - `target`: Target position.
/// - `max_range`: Radius of the cone.
/// - `half_angle_rad`: Half-angle of the cone in radians (e.g. $\pi / 4 = 45^\circ$, full arc $90^\circ$).
pub fn validate_cone_target(
    origin: Vec3,
    facing: Vec3,
    target: Vec3,
    max_range: f32,
    half_angle_rad: f32,
) -> Result<f32, SpatialQueryError> {
    let dist = validate_point_range(origin, target, max_range)?;
    if dist < 1e-4 {
        // Target is at the exact origin
        return Ok(dist);
    }

    let facing_norm = facing
        .normalized()
        .ok_or(SpatialQueryError::InvalidFacingVector)?;
    let to_target = Vec3::new(
        (target.x - origin.x) / dist,
        (target.y - origin.y) / dist,
        (target.z - origin.z) / dist,
    );

    let dot = facing_norm.dot(&to_target);
    let cos_half_angle = half_angle_rad.cos();

    if dot >= cos_half_angle {
        Ok(dist)
    } else {
        Err(SpatialQueryError::TargetOutsideCone)
    }
}

/// Queries all entities in the [`Octree`] within a spherical radius, sorted by distance.
pub fn query_sphere_targets(
    octree: &Octree,
    center: Vec3,
    radius: f32,
    max_targets: usize,
) -> Vec<(Guid, f32)> {
    if max_targets == 0 || radius < 0.0 || radius.is_nan() {
        return Vec::new();
    }
    let center_coords = (center.x, center.y, center.z);
    let mut nearby = Vec::new();
    octree.query_radius_with_dist_sq_into(center_coords, radius, &mut nearby);

    if nearby.len() > max_targets {
        nearby.select_nth_unstable_by(max_targets, |a, b| {
            a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal)
        });
        nearby.truncate(max_targets);
    }

    // Sort surviving results by ascending squared distance, computing sqrt only on final survivors
    nearby.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
    nearby
        .into_iter()
        .map(|(guid, _, dist_sq)| (guid, dist_sq.sqrt()))
        .collect()
}

/// Candidate entity for spatial target selection (local entity or ghost replica).
#[derive(Debug, Clone, PartialEq)]
pub struct SpatialTargetCandidate {
    pub guid: Guid,
    pub owning_node_id: u32,
    pub position: Vec3,
    pub is_alive: bool,
    pub is_friendly: bool,
}

impl SpatialTargetCandidate {
    pub fn new(
        guid: Guid,
        owning_node_id: u32,
        position: Vec3,
        is_alive: bool,
        is_friendly: bool,
    ) -> Self {
        Self {
            guid,
            owning_node_id,
            position,
            is_alive,
            is_friendly,
        }
    }
}

/// Filters and sorts candidate targets within a spherical radius around `center`.
///
/// Returns candidates sorted in ascending order by distance to `center`.
pub fn gather_sphere_candidates(
    candidates: &[SpatialTargetCandidate],
    center: Vec3,
    radius: f32,
    max_targets: usize,
    require_alive: bool,
) -> Vec<SpatialTargetCandidate> {
    if max_targets == 0 || radius < 0.0 || radius.is_nan() {
        return Vec::new();
    }
    let radius_sq = radius * radius;
    let mut scored: Vec<(&SpatialTargetCandidate, f32)> = candidates
        .iter()
        .filter(|c| !require_alive || c.is_alive)
        .filter_map(|c| {
            let dx = c.position.x - center.x;
            let dy = c.position.y - center.y;
            let dz = c.position.z - center.z;
            let dist_sq = dx * dx + dy * dy + dz * dz;
            if dist_sq <= radius_sq {
                Some((c, dist_sq))
            } else {
                None
            }
        })
        .collect();

    if scored.len() > max_targets {
        scored.select_nth_unstable_by(max_targets, |a, b| {
            a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)
        });
        scored.truncate(max_targets);
    }

    scored.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().map(|(c, _)| c.clone()).collect()
}

/// Filters and sorts candidate targets within a cone/cleave arc.
///
/// Returns candidates sorted in ascending order by distance to `origin`.
pub fn gather_cone_candidates(
    candidates: &[SpatialTargetCandidate],
    origin: Vec3,
    facing: Vec3,
    max_range: f32,
    half_angle_rad: f32,
    max_targets: usize,
    require_alive: bool,
) -> Vec<SpatialTargetCandidate> {
    let mut scored: Vec<(&SpatialTargetCandidate, f32)> = candidates
        .iter()
        .filter(|c| !require_alive || c.is_alive)
        .filter_map(|c| {
            match validate_cone_target(origin, facing, c.position, max_range, half_angle_rad) {
                Ok(dist) => Some((c, dist)),
                Err(_) => None,
            }
        })
        .collect();

    scored.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(max_targets);
    scored.into_iter().map(|(c, _)| c.clone()).collect()
}

/// Partitions a list of target candidates into local candidates and peer node batches.
///
/// Peer node batches are grouped deterministically in a [`std::collections::BTreeMap`] keyed by node ID.
pub fn partition_candidates_by_node(
    candidates: &[SpatialTargetCandidate],
    local_node_id: u32,
) -> (
    Vec<SpatialTargetCandidate>,
    std::collections::BTreeMap<u32, Vec<SpatialTargetCandidate>>,
) {
    let mut local = Vec::new();
    let mut remote_batches: std::collections::BTreeMap<u32, Vec<SpatialTargetCandidate>> =
        std::collections::BTreeMap::new();

    for candidate in candidates {
        if candidate.owning_node_id == local_node_id {
            local.push(candidate.clone());
        } else {
            remote_batches
                .entry(candidate.owning_node_id)
                .or_default()
                .push(candidate.clone());
        }
    }

    (local, remote_batches)
}

/// Checks whether a ray from `origin` to `target` intersects an Axis-Aligned Bounding Box (AABB)
/// using the slab method.
///
/// Returns `true` if an intersection occurs before reaching the target.
pub fn ray_intersects_aabb(origin: Vec3, target: Vec3, aabb: &BoundingBox3D) -> bool {
    let dir = Vec3::new(
        target.x - origin.x,
        target.y - origin.y,
        target.z - origin.z,
    );
    let target_dist = dir.length();
    if target_dist < 1e-6 {
        return false;
    }

    match aabb.intersect_ray_with_normal(
        (origin.x, origin.y, origin.z),
        (dir.x, dir.y, dir.z),
        target_dist,
    ) {
        Some((t, _normal)) => t < target_dist - 1e-4,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guid::EntityType;

    #[test]
    fn test_validate_point_range() {
        let p1 = Vec3::new(0.0, 0.0, 0.0);
        let p2 = Vec3::new(10.0, 0.0, 0.0);

        assert!(validate_point_range(p1, p2, 10.0).is_ok());
        assert!(validate_point_range(p1, p2, 15.0).is_ok());
        assert!(matches!(
            validate_point_range(p1, p2, 9.9),
            Err(SpatialQueryError::TargetOutOfRange { .. })
        ));
    }

    #[test]
    fn test_validate_cone_target() {
        let origin = Vec3::new(0.0, 0.0, 0.0);
        let facing = Vec3::new(1.0, 0.0, 0.0); // Facing +X
        let half_angle = std::f32::consts::FRAC_PI_4; // 45 deg

        // Directly in front at (5, 0, 0)
        let in_front = Vec3::new(5.0, 0.0, 0.0);
        assert!(validate_cone_target(origin, facing, in_front, 10.0, half_angle).is_ok());

        // Angled within 45 deg: at (5, 4, 0) -> angle = atan(4/5) ~ 38.6 deg < 45 deg
        let angled = Vec3::new(5.0, 4.0, 0.0);
        assert!(validate_cone_target(origin, facing, angled, 10.0, half_angle).is_ok());

        // Angled outside 45 deg: at (5, 6, 0) -> angle = atan(6/5) ~ 50.2 deg > 45 deg
        let outside_angle = Vec3::new(5.0, 6.0, 0.0);
        assert!(matches!(
            validate_cone_target(origin, facing, outside_angle, 10.0, half_angle),
            Err(SpatialQueryError::TargetOutsideCone)
        ));

        // Behind at (-5, 0, 0)
        let behind = Vec3::new(-5.0, 0.0, 0.0);
        assert!(matches!(
            validate_cone_target(origin, facing, behind, 10.0, half_angle),
            Err(SpatialQueryError::TargetOutsideCone)
        ));
    }

    #[test]
    fn test_query_sphere_targets_sorting_and_cap() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut octree = Octree::new(bounds);
        let g1 = Guid::new(EntityType::Npc, 1, 1);
        let g2 = Guid::new(EntityType::Npc, 1, 2);
        let g3 = Guid::new(EntityType::Npc, 1, 3);

        octree.insert(g1, (10.0, 0.0, 0.0));
        octree.insert(g2, (2.0, 0.0, 0.0));
        octree.insert(g3, (5.0, 0.0, 0.0));

        let results = query_sphere_targets(&octree, Vec3::new(0.0, 0.0, 0.0), 15.0, 2);
        assert_eq!(results.len(), 2);
        // Sorted ascending: g2 (dist 2.0), g3 (dist 5.0)
        assert_eq!(results[0].0, g2);
        assert_eq!(results[1].0, g3);
    }

    #[test]
    fn test_ray_intersects_aabb_los() {
        let origin = Vec3::new(0.0, 0.0, 0.0);
        let target = Vec3::new(20.0, 0.0, 0.0);

        // Blocking obstacle directly between origin and target: X in [8, 12]
        let obstacle = BoundingBox3D::new((8.0, -2.0, -2.0), (12.0, 2.0, 2.0));
        assert!(ray_intersects_aabb(origin, target, &obstacle));

        // Off-path obstacle: Y in [5, 10]
        let off_path = BoundingBox3D::new((8.0, 5.0, -2.0), (12.0, 10.0, 2.0));
        assert!(!ray_intersects_aabb(origin, target, &off_path));

        // Obstacle behind target: X in [25, 30]
        let behind_target = BoundingBox3D::new((25.0, -2.0, -2.0), (30.0, 2.0, 2.0));
        assert!(!ray_intersects_aabb(origin, target, &behind_target));
    }

    #[test]
    fn test_candidate_gathering_and_partitioning() {
        let c_local = SpatialTargetCandidate::new(
            Guid::new(EntityType::Player, 1, 1),
            1,
            Vec3::new(3.0, 0.0, 0.0),
            true,
            false,
        );
        let c_remote1 = SpatialTargetCandidate::new(
            Guid::new(EntityType::Player, 2, 2),
            2,
            Vec3::new(1.0, 0.0, 0.0),
            true,
            false,
        );
        let c_remote2 = SpatialTargetCandidate::new(
            Guid::new(EntityType::Player, 3, 3),
            3,
            Vec3::new(6.0, 0.0, 0.0),
            true,
            false,
        );
        let c_dead = SpatialTargetCandidate::new(
            Guid::new(EntityType::Player, 2, 4),
            2,
            Vec3::new(2.0, 0.0, 0.0),
            false,
            false,
        );

        let all = vec![
            c_local.clone(),
            c_remote1.clone(),
            c_remote2.clone(),
            c_dead.clone(),
        ];

        // Sphere gathering requiring alive
        let in_sphere = gather_sphere_candidates(&all, Vec3::new(0.0, 0.0, 0.0), 5.0, 10, true);
        assert_eq!(in_sphere.len(), 2);
        // Sorted ascending: c_remote1 (dist 1.0), c_local (dist 3.0)
        assert_eq!(in_sphere[0].guid, c_remote1.guid);
        assert_eq!(in_sphere[1].guid, c_local.guid);

        // Partitioning
        let (local, remote_batches) = partition_candidates_by_node(&in_sphere, 1);
        assert_eq!(local.len(), 1);
        assert_eq!(local[0].guid, c_local.guid);

        assert_eq!(remote_batches.len(), 1);
        let batch_node2 = remote_batches.get(&2).expect("node 2 batch exists");
        assert_eq!(batch_node2.len(), 1);
        assert_eq!(batch_node2[0].guid, c_remote1.guid);

        // Cone gathering
        let in_cone = gather_cone_candidates(
            &all,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            10.0,
            std::f32::consts::FRAC_PI_4,
            10,
            true,
        );
        assert_eq!(in_cone.len(), 3);
        assert_eq!(in_cone[0].guid, c_remote1.guid);
        assert_eq!(in_cone[1].guid, c_local.guid);
        assert_eq!(in_cone[2].guid, c_remote2.guid);
    }
}
