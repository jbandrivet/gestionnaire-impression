//! Ajouter et supprimer des imprimantes dans l'ordinateur (lpadmin, lpinfo).

use crate::encre::{self, File};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
pub struct Trouvee {
    pub nom: String,
    pub uri: String,
    /// Identité donnée par une imprimante sans IPP, pour choisir son pilote ; rien = sans pilote
    pub identite: Option<String>,
}

impl Trouvee {
    pub fn liaison(&self) -> &'static str {
        if self.uri.starts_with("usb:") || self.uri.contains(":/usb/") || self.uri.contains("//localhost:600") { "USB" } else { "réseau" }
    }
}

/// Ajoutée par le système lui-même : elle reviendrait aussitôt supprimée
pub fn automatique(f: &File) -> bool {
    f.uri.starts_with("implicitclass:")
}

/// Appareils annoncés par `lpinfo -l -v`, sans les lignes générales (« ipp », « socket »…)
fn lire_appareils(t: &str) -> Vec<Trouvee> {
    let mut l = Vec::new();
    for bloc in t.split("Device: uri = ").skip(1) {
        let uri = bloc.lines().next().unwrap_or("").trim();
        let champ = |c: &str| {
            bloc.lines().find_map(|l| l.trim().strip_prefix(c)).and_then(|r| r.trim_start().strip_prefix('=')).map(|v| v.trim().to_string()).unwrap_or_default()
        };
        let vrai = uri.starts_with("hp:/") || ["usb://", "socket://", "lpd://"].iter().any(|s| uri.starts_with(s) && uri.len() > s.len());
        if !vrai {
            continue;
        }
        let modele = champ("make-and-model");
        let identite = champ("device-id");
        let nom = if modele.is_empty() || modele == "Unknown" { champ("info") } else { modele.clone() };
        l.push(Trouvee { nom, uri: uri.into(), identite: Some(if identite.is_empty() { format!("MDL:{modele};") } else { identite }) });
    }
    l
}

pub fn chercher() -> Vec<Trouvee> {
    let (files, ipp, autres) = std::thread::scope(|s| {
        let a = s.spawn(|| {
            let o = Command::new("timeout").args(["40", "/usr/sbin/lpinfo", "-l", "-v"]).env("LC_ALL", "C").stdin(Stdio::null()).output();
            o.map(|o| lire_appareils(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
        });
        let i = s.spawn(encre::joignables);
        (encre::files(), i.join().unwrap_or_default(), a.join().unwrap_or_default())
    });
    let ipp = ipp.into_iter().map(|(uri, modele)| Trouvee { nom: modele, uri, identite: None });
    nouvelles(&files, ipp.chain(autres).collect())
}

fn nouvelles(files: &[File], l: Vec<Trouvee>) -> Vec<Trouvee> {
    let mut s: Vec<Trouvee> = Vec::new();
    for t in l {
        if !files.iter().any(|f| f.uri == t.uri) && !s.iter().any(|v| v.uri == t.uri) {
            s.push(t);
        }
    }
    s
}

/// Imprimante à une adresse donnée par l'utilisateur
pub fn a_l_adresse(adresse: &str) -> Result<Trouvee, String> {
    let a = adresse.trim();
    if a.is_empty() || !a.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c)) {
        return Err("Écrivez seulement l'adresse, par exemple 192.168.1.20".into());
    }
    for s in ["ipp", "ipps"] {
        let uri = format!("{s}://{a}/ipp/print");
        if let Some(m) = encre::modele(&uri) {
            return Ok(Trouvee { nom: if m.is_empty() { format!("Imprimante {a}") } else { m }, uri, identite: None });
        }
    }
    Err(format!("Aucune imprimante ne répond à l'adresse {a}."))
}

/// Nom accepté par CUPS, différent de ceux déjà pris
fn nom_libre(nom: &str, pris: &[String]) -> String {
    let mut n = String::new();
    for c in nom.chars() {
        if c.is_ascii_alphanumeric() {
            n.push(c);
        } else if !n.is_empty() && !n.ends_with('_') {
            n.push('_');
        }
    }
    let n: String = n.trim_end_matches('_').chars().take(100).collect();
    let n = if n.is_empty() { "Imprimante".to_string() } else { n };
    let libre = |x: &str| !pris.iter().any(|p| p.eq_ignore_ascii_case(x));
    if libre(&n) { n } else { (2..).map(|i| format!("{n}_{i}")).find(|x| libre(x)).unwrap() }
}

/// Sans mot de passe pour le groupe lpadmin, sinon la fenêtre de mot de passe du système
fn lpadmin(a: &[&str]) -> Result<(), String> {
    let groupes = Command::new("id").arg("-nG").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let mut c = if groupes.split_whitespace().any(|g| g == "lpadmin" || g == "root") {
        // setsid : pas de question posée dans un terminal que personne ne regarde
        let mut c = Command::new("setsid");
        c.args(["-w", "/usr/sbin/lpadmin"]);
        c
    } else {
        let mut c = Command::new("pkexec");
        c.arg("/usr/sbin/lpadmin");
        c
    };
    let o = c.args(a).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    match o.status.code() {
        Some(0) => Ok(()),
        Some(126) => Err("annulé.".into()),
        _ => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
    }
}

fn pilote(identite: &str) -> Result<String, String> {
    let o = Command::new("timeout")
        .args(["40", "/usr/sbin/lpinfo", "--device-id", identite, "-m"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    premier_pilote(&String::from_utf8_lossy(&o.stdout)).ok_or_else(|| "aucun pilote trouvé dans l'ordinateur pour ce modèle.".into())
}

fn premier_pilote(t: &str) -> Option<String> {
    t.lines().filter_map(|l| l.split_whitespace().next()).find(|p| *p != "everywhere" && *p != "raw").map(String::from)
}

pub fn ajouter(t: &Trouvee) -> Result<String, String> {
    let pris: Vec<String> = encre::files().into_iter().map(|f| f.nom).collect();
    let nom = nom_libre(&t.nom, &pris);
    let modele = match &t.identite {
        None => "everywhere".to_string(),
        Some(i) => pilote(i)?,
    };
    if let Err(e) = lpadmin(&["-p", &nom, "-D", &t.nom, "-v", &t.uri, "-m", &modele, "-E"]) {
        // Pas de file à moitié faite
        if encre::files().iter().any(|f| f.nom == nom) {
            let _ = lpadmin(&["-x", &nom]);
        }
        return Err(e);
    }
    if encre::files().iter().any(|f| f.nom == nom) { Ok(nom) } else { Err("l'imprimante n'a pas été enregistrée.".into()) }
}

pub fn supprimer(nom: &str) -> Result<(), String> {
    lpadmin(&["-x", nom])
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn noms() {
        assert_eq!(nom_libre("Canon TS3300 series", &[]), "Canon_TS3300_series");
        assert_eq!(nom_libre("-x / é", &["X".into()]), "x_2");
        assert_eq!(nom_libre("é", &[]), "Imprimante");
    }

    #[test]
    fn appareils_sans_lignes_generales() {
        let t = "Device: uri = ipp\n        class = network\n        info = Internet\n        make-and-model = Unknown\n        device-id = \nDevice: uri = hp\n        class = direct\nDevice: uri = hp:/usb/Deskjet_F4500_series?serial=CN\n        class = direct\n        info = HP Deskjet F4500 series USB\n        make-and-model = HP Deskjet F4500 series\n        device-id = MFG:HP;MDL:Deskjet F4500 series;\n        location = \nDevice: uri = socket\n        class = network\n";
        let l = lire_appareils(t);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].nom.as_str(), l[0].liaison()), ("HP Deskjet F4500 series", "USB"));
        assert_eq!(l[0].identite.as_deref(), Some("MFG:HP;MDL:Deskjet F4500 series;"));
        let f = File { uri: l[0].uri.clone(), ..Default::default() };
        assert!(nouvelles(&[f], l).is_empty());
    }

    #[test]
    fn pilote_propre() {
        assert_eq!(premier_pilote("everywhere IPP Everywhere\ndrv:///x.ppd HP X\n").as_deref(), Some("drv:///x.ppd"));
        assert_eq!(premier_pilote("everywhere IPP Everywhere\n"), None);
    }

    #[test]
    fn adresse_refusee() {
        assert!(a_l_adresse("a b;rm").is_err());
        assert!(a_l_adresse("").is_err());
    }

    /// Avec une fausse imprimante : GI_FAUSSE=localhost:8631
    #[test]
    fn ajout_puis_suppression() {
        let Ok(a) = std::env::var("GI_FAUSSE") else { return };
        let avant: Vec<String> = encre::files().into_iter().map(|f| f.nom).collect();
        let t = a_l_adresse(&a).unwrap();
        println!("trouvée : {t:?}");
        let n1 = ajouter(&t).unwrap();
        let n2 = ajouter(&t).unwrap();
        println!("ajoutées : {n1} {n2}");
        assert_ne!(n1, n2);
        for n in [&n1, &n2] {
            assert!(!avant.contains(n));
            supprimer(n).unwrap();
        }
        let apres: Vec<String> = encre::files().into_iter().map(|f| f.nom).collect();
        assert_eq!(avant, apres);
        assert!(supprimer("n_existe_pas_du_tout").is_err());
    }

    #[test]
    fn pilote_de_la_hp() {
        if std::env::var_os("GI_FAUSSE").is_some() {
            println!("{:?}", pilote("MFG:HP;MDL:Deskjet F4500 series;CMD:LDL,DW-PCL;"));
        }
    }
}
