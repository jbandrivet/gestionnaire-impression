//! Mise à jour automatique depuis les versions publiées sur GitHub.
//!
//! Au démarrage, un fil de travail lit la dernière version publiée. Si elle est plus
//! récente, il lance par pkexec le script installé par le paquet, qui télécharge et
//! installe le .deb. Polkit le permet sans mot de passe à la personne devant l'écran.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::thread;

const URL_DERNIERE: &str = "https://api.github.com/repos/jbandrivet/gestionnaire-impression/releases/latest";
/// Installé par le paquet : lancé par pkexec, il télécharge et installe une version donnée.
const AUTO_MAJ: &str = "/usr/libexec/gestionnaire-impression/auto-maj";
const ACTION_AUTO_MAJ: &str = "org.gestionnaireimpression.automaj";

pub enum Message {
    /// Nouvelle version installée : elle servira au prochain lancement.
    Installee(String),
    /// Nouvelle version trouvée mais pas installée.
    NonInstallee { version: String, raison: String },
}

/// Vrai si la version `a` (« 1.2.0 ») est plus récente que `b`.
pub fn plus_recente(a: &str, b: &str) -> bool {
    let lire = |v: &str| -> Vec<u64> { v.split('.').map(|x| x.parse().unwrap_or(0)).collect() };
    let (mut a, mut b) = (lire(a), lire(b));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

fn version_valide(v: &str) -> bool {
    !v.is_empty() && !v.starts_with('.') && v.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// Tire `"tag_name": "v1.2.0"` de la réponse de GitHub.
fn lire_tag(json: &str) -> Option<String> {
    let apres = &json[json.find("\"tag_name\"")? + 10..];
    let debut = apres.find('"')? + 1;
    let fin = debut + apres[debut..].find('"')?;
    Some(apres[debut..fin].trim_start_matches('v').to_owned())
}

fn derniere_version() -> Option<String> {
    let sortie = Command::new("curl")
        .args(["-fsSL", "-m", "10", "--proto", "=https", "-H", "Accept: application/vnd.github+json"])
        .args(["-A", concat!("gestionnaire-impression/", env!("CARGO_PKG_VERSION")), URL_DERNIERE])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !sortie.status.success() {
        return None;
    }
    lire_tag(&String::from_utf8_lossy(&sortie.stdout))
}

/// Polkit permet-il la mise à jour sans mot de passe (personne assise devant l'écran) ?
fn auto_maj_permise() -> bool {
    Command::new("pkcheck")
        .args(["--action-id", ACTION_AUTO_MAJ, "--process", &std::process::id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn installer(version: &str) -> Result<(), String> {
    let sortie = Command::new("pkexec").args([AUTO_MAJ, version]).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if sortie.status.success() {
        return Ok(());
    }
    let erreur = String::from_utf8_lossy(&sortie.stderr);
    Err(erreur.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("échec").trim().to_owned())
}

/// Lance la recherche en tâche de fond. Rien n'est fait quand le logiciel tourne
/// depuis les sources (pas de script installé).
pub fn chercher(ctx: eframe::egui::Context) -> Option<Receiver<Message>> {
    if !Path::new(AUTO_MAJ).exists() || std::env::var_os("GI_CAPTURE").is_some() {
        return None;
    }
    let (envoi, reception) = channel();
    thread::spawn(move || {
        let Some(version) = derniere_version() else { return };
        if !version_valide(&version) || !plus_recente(&version, env!("CARGO_PKG_VERSION")) {
            return;
        }
        let message = if !auto_maj_permise() {
            Message::NonInstallee { version, raison: "droits refusés".into() }
        } else {
            match installer(&version) {
                Ok(()) => Message::Installee(version),
                Err(raison) => Message::NonInstallee { version, raison },
            }
        };
        let _ = envoi.send(message);
        ctx.request_repaint();
    });
    Some(reception)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparaison_des_versions() {
        assert!(plus_recente("1.1.0", "1.0.0"));
        assert!(plus_recente("1.10.0", "1.9.3"));
        assert!(plus_recente("2", "1.9.9"));
        assert!(!plus_recente("1.0.0", "1.0.0"));
        assert!(!plus_recente("1.0", "1.0.0"));
        assert!(!plus_recente("0.9.9", "1.0.0"));
    }

    #[test]
    fn versions_refusees() {
        assert!(version_valide("1.2.0"));
        assert!(!version_valide(""));
        assert!(!version_valide("1.2.0;rm"));
        assert!(!version_valide("-1"));
        assert!(!version_valide(".1"));
    }

    #[test]
    fn lecture_du_tag() {
        let json = r#"{"url":"x","tag_name": "v1.2.0","name":"Gestionnaire Impression 1.2.0"}"#;
        assert_eq!(lire_tag(json).as_deref(), Some("1.2.0"));
        assert_eq!(lire_tag("{}"), None);
    }
}
