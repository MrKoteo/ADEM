//! Чтение планировщика и задач из сохранения.

use super::*;
use super::reader::Reader;

/// Декодирует вид задачи. Координаты чанков проверяются против размера
/// мира: битый файл не должен довести симуляцию до выхода за границы
/// `chunks` при первом исполнении задачи.
pub(super) fn read_task_kind(r: &mut Reader<'_>, chunks_per_side: u32) -> Result<TaskKind, SaveError> {
    let tag = r.read_u8()?;
    Ok(match tag {
        0 => TaskKind::TimeOfDayChanged,
        1 => TaskKind::SeasonChanged,
        2 => {
            let (chunk, local_index) = read_chunk_task(r, chunks_per_side)?;
            TaskKind::ObjectGrowth { chunk, local_index }
        }
        3 => {
            let owner = r.read_u64()?;
            let need = NeedKind::from_discriminant(r.read_u8()?)
                .ok_or(SaveError::BadData("вид потребности"))?;
            TaskKind::NeedThreshold { owner, need }
        }
        4 => TaskKind::Marker(r.read_u32()?),
        5 => {
            let (chunk, local_index) = read_chunk_task(r, chunks_per_side)?;
            TaskKind::GrassSpread { chunk, local_index }
        }
        6 => {
            let chunk = read_chunk_pos(r, chunks_per_side)?;
            TaskKind::BushGrowth { chunk }
        }
        7 => {
            let (chunk, local_index) = read_chunk_task(r, chunks_per_side)?;
            TaskKind::WaterErosion { chunk, local_index }
        }
        8 => {
            let (chunk, local_index) = read_chunk_task(r, chunks_per_side)?;
            TaskKind::CropGrowth { chunk, local_index }
        }
        9 => {
            let (chunk, local_index) = read_chunk_task(r, chunks_per_side)?;
            TaskKind::StationTick { chunk, local_index }
        }
        10 => {
            let (chunk, local_index) = read_chunk_task(r, chunks_per_side)?;
            TaskKind::FarmlandRevert { chunk, local_index }
        }
        11 => {
            let entity = r.read_u64()?;
            let knowledge = r.read_u16()?;
            TaskKind::Study { entity, knowledge }
        }
        _ => return Err(SaveError::BadData("вид задачи")),
    })
}

/// Читает пару (чанк, локальный индекс) для задач на тайл.
pub(super) fn read_chunk_task(r: &mut Reader<'_>, chunks_per_side: u32) -> Result<(ChunkPos, u8), SaveError> {
    let chunk = read_chunk_pos(r, chunks_per_side)?;
    let local_index = r.read_u8()?;
    Ok((chunk, local_index))
}

/// Читает позицию чанка; вне мира — повреждённые данные.
pub(super) fn read_chunk_pos(r: &mut Reader<'_>, chunks_per_side: u32) -> Result<ChunkPos, SaveError> {
    let x = r.read_u32()?;
    let y = r.read_u32()?;
    if x >= chunks_per_side || y >= chunks_per_side {
        return Err(SaveError::BadData("чанк задачи вне мира"));
    }
    Ok(ChunkPos { x, y })
}
