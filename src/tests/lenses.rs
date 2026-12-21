use bevy::asset::Assets;
use bevy::prelude::Image;

use crate::rendering::lenses::{
    LENS_BUILDING, LENS_SENTIENT, lens_texture_image, mark_dirty_building_chunks,
    refresh_building_mask,
};
use crate::rendering::lenses::upload_lens_if_changed;
use crate::simulation::{ChunkPos, World, WorldSize};

#[test]
fn lens_mask_bits_combine_and_clear_independently() {
    assert_eq!(LENS_SENTIENT, 1);
    assert_eq!(LENS_BUILDING, 2);
    assert_eq!(LENS_SENTIENT | LENS_BUILDING, 3);

    let mut mask = LENS_SENTIENT | LENS_BUILDING;
    mask &= !LENS_SENTIENT;
    assert_eq!(mask, LENS_BUILDING);
    mask |= LENS_SENTIENT;
    mask |= LENS_SENTIENT;
    assert_eq!(mask, LENS_SENTIENT | LENS_BUILDING);
}

#[test]
fn dirty_building_chunks_are_deduplicated() {
    let side = 4;
    let mut mask = vec![0_u8; side * side];
    mark_dirty_building_chunks(
        &mut mask,
        side,
        &[
            ChunkPos { x: 0, y: 0 },
            ChunkPos { x: 0, y: 0 },
            ChunkPos { x: 1, y: 1 },
            ChunkPos { x: 64, y: 0 },
        ],
    );
    assert_ne!(mask[0] & 0x80, 0, "чанк (0,0) отмечен");
    assert_ne!(mask[1 * side + 1] & 0x80, 0, "чанк (1,1) отмечен");
    for (index, bits) in mask.iter().enumerate() {
        if index == 0 || index == 1 * side + 1 {
            continue;
        }
        assert_eq!(*bits, 0, "лишний изменённый чанк {index}");
    }
}

#[test]
fn building_refresh_clears_service_bit_before_upload() {
    let world = World::new(WorldSize::new(128), 1);
    let side = world.chunks_per_side as usize;
    let mut mask = vec![0_u8; side * side];
    mark_dirty_building_chunks(&mut mask, side, &[ChunkPos { x: 1, y: 0 }]);
    assert_ne!(mask[1] & 0x80, 0);

    refresh_building_mask(&world, &mut mask, false);

    assert_eq!(mask[1], 0, "служебный бит снят, зданий в пустом мире нет");
    assert!(
        mask.iter().all(|bits| bits & 0x80 == 0),
        "служебный бит не должен остаться в маске"
    );
}

#[test]
fn lens_texture_uploads_only_when_mask_changes() {
    let mut images = Assets::<Image>::default();
    let handle = images.add(lens_texture_image(2, &[0; 4]));
    let mut mask = [LENS_SENTIENT, 0, LENS_BUILDING, LENS_SENTIENT | LENS_BUILDING];

    assert!(upload_lens_if_changed(&mut images, &handle, &mask));
    assert_eq!(
        images.get(&handle).and_then(|image| image.data.as_deref()),
        Some(&mask[..])
    );
    assert!(
        !upload_lens_if_changed(&mut images, &handle, &mask),
        "совпадающая маска не должна помечать ассет изменённым"
    );
    mask[0] = 0;
    assert!(upload_lens_if_changed(&mut images, &handle, &mask));
}
