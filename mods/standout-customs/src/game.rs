//! The natives the debug tools call from the tick, under shorter names and
//! with the lists they answer already read.

use vise::natives::{ENTITY, ITEMDATABASE, PED, PLAYER, VEHICLE};
use vise::rage::{Array, ArrayError, OutArray};
use vise::{Error, Native, NativeHandle, NativeInvoker, Out, Result};

/// The game, for as long as the tick lasts.
#[derive(Debug, Clone, Copy)]
pub struct Game<'tick> {
    natives: NativeInvoker<'tick>,
}

impl<'tick> Game<'tick> {
    pub fn new(natives: NativeInvoker<'tick>) -> Self {
        Self { natives }
    }

    pub fn player_ped(&self) -> Result<NativeHandle> {
        self.natives.call(PLAYER::PLAYER_PED_ID, ())
    }

    /// The vehicle `ped` is in.
    pub fn vehicle_ped_is_using(&self, ped: NativeHandle) -> Result<NativeHandle> {
        self.natives
            .call(PED::GET_VEHICLE_PED_IS_USING, (ped, false))
    }

    pub fn exists(&self, entity: NativeHandle) -> Result<bool> {
        self.natives.call(ENTITY::DOES_ENTITY_EXIST, entity)
    }

    /// The 64-bit MurmurHash3 model hash.
    pub fn entity_model(&self, entity: NativeHandle) -> Result<u64> {
        self.natives.call(ENTITY::GET_ENTITY_MODEL, entity)
    }

    /// The vehicle the player is in.
    pub fn players_vehicle(&self) -> Result<NativeHandle> {
        let vehicle = self.vehicle_ped_is_using(self.player_ped()?)?;
        if !vehicle.is_valid() || !self.exists(vehicle)? {
            return Err(Error::msg("not in a vehicle"));
        }
        Ok(vehicle)
    }

    /// The list `native` answers for `vehicle`.
    fn vehicle_list(
        &self,
        native: Native<fn(NativeHandle, Out<Array>)>,
        vehicle: NativeHandle,
    ) -> Result<Vec<u32>> {
        let mut out = OutArray::new();
        self.natives.call(native, (vehicle, &mut out))?;
        out.hashes()
            .map_err(|why| Error::from(why).context(native.name()))
    }

    pub fn shop_presets(&self, vehicle: NativeHandle) -> Result<Vec<u32>> {
        self.vehicle_list(VEHICLE::_GET_SHOP_VEHICLE_PRESETS, vehicle)
    }

    pub fn mod_slots(&self, vehicle: NativeHandle) -> Result<Vec<u32>> {
        self.vehicle_list(VEHICLE::_GET_MOD_SLOTS_FOR_VEHICLE, vehicle)
    }

    pub fn mod_items_on(&self, vehicle: NativeHandle) -> Result<Vec<u32>> {
        self.vehicle_list(VEHICLE::_GET_MOD_ITEMS_ON_VEHICLE, vehicle)
    }

    /// The vehicle's item-database key.
    pub fn current_vehicle_item(&self, vehicle: NativeHandle) -> Result<u32> {
        self.natives
            .call(VEHICLE::_GET_CURRENT_VEHICLE_ITEM, vehicle)
    }

    pub fn current_mod_in_slot(&self, vehicle: NativeHandle, slot: u32) -> Result<u32> {
        self.natives.call(
            VEHICLE::_GET_CURRENT_MOD_ITEM_IN_SLOT_ON_VEHICLE,
            (vehicle, slot),
        )
    }

    pub fn mod_item_slot(&self, item: u32) -> Result<u32> {
        self.natives.call(VEHICLE::_GET_VEHICLE_MOD_ITEM_SLOT, item)
    }

    pub fn mod_item_category(&self, item: u32) -> Result<u32> {
        self.natives
            .call(VEHICLE::_GET_VEHICLE_MOD_CATEGORY_FROM_ITEM, item)
    }

    pub fn shop_types_for_mod(&self, item: u32) -> Result<Vec<u32>> {
        let mut out = OutArray::new();
        self.natives
            .call(VEHICLE::_GET_SHOP_TYPES_FOR_MOD_ITEM, (item, &mut out))?;
        match out.into_array() {
            Ok(types) => Ok(types.u32s()),
            Err(ArrayError::Null) => Ok(Vec::new()),
            Err(why) => Err(why.into()),
        }
    }

    pub fn item_blocked(&self, item: u32) -> Result<bool> {
        self.natives
            .call(ITEMDATABASE::_ITEMDATABASE_IS_ITEM_BLOCKED, item)
    }

    // --- The rest change the vehicle. Only the preset menu uses them. ---

    /// VISE's trainer uses this native for its "factory versions" menu.
    pub fn apply_preset(&self, vehicle: NativeHandle, preset: u32) -> Result<()> {
        self.natives
            .call(VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH, (vehicle, preset))
    }

    pub fn add_mod(&self, vehicle: NativeHandle, item: u32) -> Result<()> {
        self.natives
            .call(VEHICLE::_ADD_MOD_ITEM_TO_VEHICLE, (vehicle, item))
    }

    pub fn remove_mod(&self, vehicle: NativeHandle, item: u32) -> Result<()> {
        self.natives
            .call(VEHICLE::_REMOVE_MOD_ITEM_FROM_VEHICLE, (vehicle, item))
    }
}
