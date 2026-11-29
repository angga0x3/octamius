use std::path::PathBuf;
use std::sync::RwLock;

use lintas_store::Database;
use lintas_vault::Vault;

use crate::commands::CommandError;

pub struct AppState {
    pub db: Database,
    #[allow(dead_code)] // used once session logs land
    pub data_dir: PathBuf,
    /// `None` means locked. Exactly one live vault, because a second copy of the
    /// DEK is a second thing to forget to wipe.
    vault: RwLock<Option<Vault>>,
}

impl AppState {
    pub fn new(db: Database, data_dir: PathBuf) -> Self {
        Self {
            db,
            data_dir,
            vault: RwLock::new(None),
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.vault
            .read()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    }

    pub fn set_vault(&self, vault: Option<Vault>) {
        if let Ok(mut slot) = self.vault.write() {
            // Dropping the previous vault wipes its DEK.
            *slot = vault;
        }
    }

    /// Runs a closure with the unlocked vault, or reports a typed error. The
    /// lock is never held across an await.
    pub fn with_vault<T>(&self, f: impl FnOnce(&Vault) -> T) -> Result<T, CommandError> {
        let guard = self
            .vault
            .read()
            .map_err(|_| CommandError::new("vault", "state rusak"))?;
        match guard.as_ref() {
            Some(vault) => Ok(f(vault)),
            None => Err(CommandError::new("vault_locked", "vault terkunci")),
        }
    }
}
