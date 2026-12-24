//! Shared SSH verification for two distinct signed documents.
use anyhow::{Result, anyhow, ensure};
use ssh_key::{PublicKey, SshSig};

pub const VICKIMOD_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIc3t24dnu7kJFLfics3WJ7yzlMvMOn0xxIjqcqAyLJQ";
pub const MAX_SIGNATURE_BYTES: usize = 8192;

pub fn verify(publisher: &str, namespace: &str, raw: &[u8], signature: &[u8]) -> Result<()> {
    ensure!(
        signature.len() <= MAX_SIGNATURE_BYTES,
        "Signature exceeds 8 KiB"
    );
    let key = PublicKey::from_openssh(publisher).map_err(|_| anyhow!("Invalid publisher"))?;
    let sig = SshSig::from_pem(signature).map_err(|_| anyhow!("Invalid signature"))?;
    key.verify(namespace, raw, &sig)
        .map_err(|_| anyhow!("Publisher signature verification failed"))
}
