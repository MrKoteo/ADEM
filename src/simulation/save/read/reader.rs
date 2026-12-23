//! Побайтовый читатель сохранения и чтение общих значений.

use super::*;

/// Читает стек: байт вида (бит `0x80` — есть тег), при теге байт
/// дискриминанта культуры, затем `count u32`. Проверяет вид и предел стака.
pub(super) fn read_stack(r: &mut Reader<'_>, error: &'static str) -> Result<ItemStack, SaveError> {
    let raw_kind = r.read_u8()?;
    let kind = ItemKind::from_discriminant(raw_kind & 0x7F)
        .ok_or(SaveError::BadData("вид предмета"))?;
    let tag = if raw_kind & 0x80 != 0 {
        let crop = crate::simulation::crops::CropKind::from_discriminant(r.read_u8()?)
            .ok_or(SaveError::BadData("вид культуры в теге"))?;
        Some(ItemTag::for_crop(crop))
    } else {
        None
    };
    let count = r.read_u32()?;
    if count == 0 || count > kind.max_stack() {
        return Err(SaveError::BadData(error));
    }
    Ok(ItemStack { kind, tag, count })
}

/// Читает `count` слотов секции `area` в приёмник `slots`. Стеки проверяются
/// на допустимый вид и предел стака; секция брони — ещё и на соответствие
/// специализации слота (`Inventory::accepts`).
pub(super) fn read_slots<const N: usize>(
    r: &mut Reader<'_>,
    area: SlotArea,
    count: usize,
    slots: &mut [Option<ItemStack>; N],
) -> Result<(), SaveError> {
    if slots.len() != count {
        return Err(SaveError::BadData("размер секции инвентаря"));
    }
    for (index, slot) in slots.iter_mut().enumerate() {
        match r.read_u8()? {
            0 => *slot = None,
            1 => {
                let stack = read_stack(r, "размер стака ума")?;
                if !Inventory::accepts(stack.kind, area, index) {
                    return Err(SaveError::BadData("предмет в чужом слоте"));
                }
                *slot = Some(stack);
            }
            _ => return Err(SaveError::BadData("тег слота ума")),
        }
    }
    Ok(())
}

/// Побайтовый читатель с курсором: отдаёт ошибку Truncated при нехватке.
pub(super) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub(super) fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    pub(super) fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], SaveError> {
        if self.remaining() < len {
            return Err(SaveError::Truncated);
        }
        let slice = &self.data[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    pub(super) fn skip(&mut self, len: usize) -> Result<(), SaveError> {
        self.read_bytes(len).map(|_| ())
    }

    pub(super) fn read_u8(&mut self) -> Result<u8, SaveError> {
        Ok(self.read_bytes(1)?[0])
    }

    pub(super) fn read_u16(&mut self) -> Result<u16, SaveError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub(super) fn read_u32(&mut self) -> Result<u32, SaveError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(super) fn read_u64(&mut self) -> Result<u64, SaveError> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_le_bytes(b.try_into().unwrap()))
    }

    pub(super) fn read_f32(&mut self) -> Result<f32, SaveError> {
        Ok(f32::from_bits(self.read_u32()?))
    }
}
