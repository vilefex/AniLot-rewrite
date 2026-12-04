//! Хранилище позиции/настроек плеера поверх `anilot_core::storage::Storage` (то же, что у приложения).

use crate::core::PlayerStore;
use crate::session::PositionKey;
use crate::settings::PlayerSettings;
use anilot_core::settings;
use anilot_core::storage::Storage;

pub struct CoreStore {
    storage: Storage,
}

impl CoreStore {
    pub fn new(storage: Storage) -> Self {
        Self { storage }
    }
}

impl PlayerStore for CoreStore {
    fn load_position(&self, key: &PositionKey) -> f64 {
        settings::saved_position(&self.storage, key.release_id, key.source_id, key.position)
    }

    fn save_position(&self, key: &PositionKey, secs: f64) {
        // Запись идёт в память, на диск — в фоновом потоке `Storage` (не на каждый кадр).
        settings::save_position(
            &self.storage,
            key.release_id,
            key.source_id,
            key.position,
            secs,
        );
    }

    fn save_settings(&self, s: &PlayerSettings) {
        s.save(&self.storage);
    }
}
