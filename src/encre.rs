//! Niveaux d'encre demandés en direct aux imprimantes (réseau ou USB) par IPP,
//! avec ipptool et ippfind (paquet cups-ipp-utils).

use eframe::egui::Color32;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::process::{Command, Stdio};
use std::time::Duration;

const ATTRIBUTS: &str = "printer-uuid,printer-make-and-model,marker-names,marker-levels,marker-low-levels,marker-colors,marker-types";

#[derive(Clone, Debug, PartialEq)]
pub struct Cartouche {
    pub nom: String,
    /// 0 à 100 ; négatif = l'imprimante ne sait pas
    pub niveau: i64,
    pub bas: i64,
    pub couleurs: Vec<Color32>,
    /// Bac d'encre usagée : c'est quand il se remplit qu'il faut le changer
    pub usagee: bool,
}

impl Cartouche {
    pub fn a_changer(&self) -> bool {
        self.niveau >= 0 && if self.usagee { self.niveau >= 90 } else { self.niveau <= self.bas }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Direct,
    /// Derniers chiffres gardés par l'ordinateur, avec leur date
    Ancien(String),
    Rien(&'static str),
}

#[derive(Clone, Debug)]
pub struct Imprimante {
    pub nom: String,
    pub source: Source,
    pub cartouches: Vec<Cartouche>,
}

/// Imprimante enregistrée dans l'ordinateur
#[derive(Clone, Debug, Default)]
pub struct File {
    pub nom: String,
    pub info: String,
    pub uri: String,
    pub date: i64,
    /// Imprime seule des deux côtés
    pub recto_verso: bool,
    pub cartouches: Vec<Cartouche>,
}

// ---------------------------------------------------------------------------
//  Lecture du XML d'ipptool
// ---------------------------------------------------------------------------
#[derive(Debug, Clone)]
enum V {
    T(String),
    N(i64),
    L(Vec<V>),
    D(Vec<(String, V)>),
}

impl V {
    fn cle(&self, c: &str) -> Option<&V> {
        match self {
            V::D(d) => d.iter().find(|(k, _)| k == c).map(|(_, v)| v),
            _ => None,
        }
    }
    fn liste(&self) -> Vec<V> {
        match self {
            V::L(l) => l.clone(),
            v => vec![v.clone()],
        }
    }
    fn textes(&self, c: &str) -> Vec<String> {
        let Some(v) = self.cle(c) else { return vec![] };
        v.liste().into_iter().filter_map(|v| if let V::T(t) = v { Some(t) } else { None }).collect()
    }
    fn texte(&self, c: &str) -> String {
        self.textes(c).into_iter().next().unwrap_or_default()
    }
    fn nombres(&self, c: &str) -> Vec<i64> {
        let Some(v) = self.cle(c) else { return vec![] };
        v.liste().into_iter().filter_map(|v| if let V::N(n) = v { Some(n) } else { None }).collect()
    }
}

fn decoder(t: &str) -> String {
    t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Prochaine balise : (texte avant, nom de la balise)
fn balise<'a>(s: &mut &'a str) -> Option<(&'a str, &'a str)> {
    let d = s.find('<')?;
    let f = d + s[d..].find('>')?;
    let r = (&s[..d], &s[d + 1..f]);
    *s = &s[f + 1..];
    Some(r)
}

fn valeur(s: &mut &str, b: &str) -> Option<V> {
    Some(match b.trim_end_matches(['/', ' ']) {
        "dict" if !b.ends_with('/') => {
            let mut d = Vec::new();
            loop {
                match balise(s)?.1 {
                    "/dict" => break,
                    "key" => {
                        let k = decoder(balise(s)?.0);
                        let b = balise(s)?.1;
                        d.push((k, valeur(s, b)?));
                    }
                    _ => return None,
                }
            }
            V::D(d)
        }
        "array" if !b.ends_with('/') => {
            let mut l = Vec::new();
            loop {
                let b = balise(s)?.1;
                if b == "/array" {
                    break;
                }
                l.push(valeur(s, b)?);
            }
            V::L(l)
        }
        "integer" if !b.ends_with('/') => V::N(balise(s)?.0.trim().parse().ok()?),
        _ if b.ends_with('/') => V::T(String::new()),
        _ => V::T(decoder(balise(s)?.0)),
    })
}

/// Groupes de réponses (un par imprimante), sans le premier qui ne dit que la langue
fn reponses(xml: &str) -> Vec<V> {
    let mut s = xml;
    while let Some((_, b)) = balise(&mut s) {
        if b == "dict" {
            let Some(r) = valeur(&mut s, b) else { return vec![] };
            let Some(t) = r.cle("Tests").and_then(|t| t.liste().into_iter().next()) else { return vec![] };
            let Some(g) = t.cle("ResponseAttributes") else { return vec![] };
            return g.liste().into_iter().skip(1).collect();
        }
    }
    vec![]
}

fn couleurs(t: &str) -> Vec<Color32> {
    t.split('#')
        .filter_map(|h| {
            let n = u32::from_str_radix(h.get(..6)?, 16).ok()?;
            Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
        })
        .collect()
}

fn traduire(nom: &str) -> String {
    match nom.trim().to_lowercase().as_str() {
        "color" | "colour" | "tri-color" | "tri-color ink" => "Couleur".into(),
        "black" | "black ink" | "black cartridge" | "black toner" | "bk" => "Noir".into(),
        "photo black" | "pbk" => "Noir photo".into(),
        "cyan" | "cyan ink" | "cyan cartridge" | "cyan toner" | "c" => "Cyan".into(),
        "magenta" | "magenta ink" | "magenta cartridge" | "magenta toner" | "m" => "Magenta".into(),
        "yellow" | "yellow ink" | "yellow cartridge" | "yellow toner" | "y" => "Jaune".into(),
        _ => nom.trim().to_string(),
    }
}

fn cartouches(v: &V) -> Vec<Cartouche> {
    let (noms, bas) = (v.textes("marker-names"), v.nombres("marker-low-levels"));
    let (coul, types) = (v.textes("marker-colors"), v.textes("marker-types"));
    v.nombres("marker-levels")
        .into_iter()
        .enumerate()
        .map(|(i, n)| Cartouche {
            nom: noms.get(i).map(|n| traduire(n)).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Cartouche {}", i + 1)),
            niveau: n.min(100),
            bas: bas.get(i).copied().filter(|b| (1..=50).contains(b)).unwrap_or(10),
            couleurs: coul.get(i).map(|c| couleurs(c)).unwrap_or_default(),
            usagee: types.get(i).is_some_and(|t| t.starts_with("waste")),
        })
        .collect()
}

// ---------------------------------------------------------------------------
//  Questions aux imprimantes
// ---------------------------------------------------------------------------
fn ipptool(uri: &str, operation: &str, attributs: &str) -> String {
    let cible = if operation == "CUPS-Get-Printers" { "" } else { "ATTR uri printer-uri $uri\n" };
    let essai = format!(
        "{{\nOPERATION {operation}\nGROUP operation-attributes-tag\nATTR charset attributes-charset utf-8\n\
         ATTR language attributes-natural-language fr\n{cible}ATTR keyword requested-attributes {attributs}\n}}\n"
    );
    questionner(uri, &essai)
}

fn questionner(uri: &str, essai: &str) -> String {
    let lance = Command::new("timeout")
        .args(["12", "ipptool", "-T", "6", "-X", uri, "/dev/stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut p) = lance else { return String::new() };
    if let Some(mut e) = p.stdin.take() {
        let _ = e.write_all(essai.as_bytes());
    }
    p.wait_with_output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn lire_files(xml: &str) -> Vec<File> {
    reponses(xml)
        .iter()
        .map(|v| File {
            nom: v.texte("printer-name"),
            info: v.texte("printer-info"),
            uri: v.texte("device-uri"),
            date: v.nombres("marker-change-time").first().copied().unwrap_or(0),
            recto_verso: v.textes("sides-supported").iter().any(|s| s.starts_with("two-sided")),
            cartouches: cartouches(v),
        })
        .filter(|f| !f.nom.is_empty())
        .collect()
}

/// Imprimantes enregistrées dans l'ordinateur
pub fn files() -> Vec<File> {
    lire_files(&ipptool(
        "ipp://localhost/",
        "CUPS-Get-Printers",
        "printer-name,printer-info,device-uri,marker-names,marker-levels,marker-low-levels,marker-colors,marker-types,marker-change-time,sides-supported",
    ))
}

/// Imprimantes annoncées sur le réseau, sans celles que partagent les ordinateurs
fn annoncees() -> Vec<String> {
    let Ok(o) = Command::new("timeout").args(["8", "ippfind", "-T", "3"]).output() else { return vec![] };
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| l.starts_with("ipp") && !l.contains("/printers/") && !l.contains("/classes/"))
        .collect()
}

/// Imprimantes branchées en USB, servies par ipp-usb à partir du port 60000
fn usb() -> Vec<String> {
    (60000..60010u16)
        .filter(|p| TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], *p)), Duration::from_millis(100)).is_ok())
        .map(|p| format!("ipp://localhost:{p}/ipp/print"))
        .collect()
}

struct Reponse {
    uri: String,
    uuid: String,
    modele: String,
    cartouches: Vec<Cartouche>,
}

fn interroger(uri: &str) -> Option<Reponse> {
    let r = reponses(&ipptool(uri, "Get-Printer-Attributes", ATTRIBUTS));
    let v = r.first()?;
    Some(Reponse { uri: uri.into(), uuid: v.texte("printer-uuid"), modele: v.texte("printer-make-and-model"), cartouches: cartouches(v) })
}

/// Imprimantes qui répondent en IPP : (adresse, modèle), chacune une seule fois
pub fn joignables() -> Vec<(String, String)> {
    let mut uris = usb();
    uris.extend(annoncees());
    let l: Vec<Reponse> = std::thread::scope(|s| {
        let t: Vec<_> = uris.iter().map(|u| s.spawn(move || interroger(u))).collect();
        t.into_iter().filter_map(|t| t.join().ok().flatten()).collect()
    });
    let mut vus: Vec<String> = Vec::new();
    l.into_iter()
        .filter(|r| {
            let neuf = r.uuid.is_empty() || !vus.contains(&r.uuid);
            vus.push(r.uuid.clone());
            neuf
        })
        .map(|r| (r.uri, if r.modele.is_empty() { "Imprimante".into() } else { r.modele }))
        .collect()
}

/// Modèle de l'imprimante à cette adresse, si elle répond
pub fn modele(uri: &str) -> Option<String> {
    interroger(uri).map(|r| r.modele)
}

/// État d'un travail d'impression (numéro IPP : 5 en cours, 9 fini, 7 annulé, 8 échoué)
pub fn etat_travail(file: &str, id: &str) -> Option<i64> {
    let uri = format!("ipp://localhost/printers/{file}");
    let essai = format!(
        "{{\nOPERATION Get-Job-Attributes\nGROUP operation-attributes-tag\nATTR charset attributes-charset utf-8\n\
         ATTR language attributes-natural-language fr\nATTR uri printer-uri $uri\nATTR integer job-id {id}\n\
         ATTR keyword requested-attributes job-state\n}}\n"
    );
    reponses(&questionner(&uri, &essai)).first()?.nombres("job-state").first().copied()
}

fn date(secondes: i64) -> String {
    Command::new("date")
        .args(["-d", &format!("@{secondes}"), "+%d/%m/%Y à %H:%M"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn simple(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

pub fn lire() -> Vec<Imprimante> {
    let (files, mut uris) = std::thread::scope(|s| {
        let a = s.spawn(annoncees);
        let f = files();
        let mut u: Vec<String> = f.iter().map(|f| f.uri.clone()).filter(|u| u.starts_with("ipp:") || u.starts_with("ipps:")).collect();
        u.extend(usb());
        u.extend(a.join().unwrap_or_default());
        (f, u)
    });
    let mut vues = Vec::new();
    uris.retain(|u| {
        let neuf = !vues.contains(u);
        vues.push(u.clone());
        neuf
    });
    let reponses: Vec<Reponse> = std::thread::scope(|s| {
        let t: Vec<_> = uris.iter().map(|u| s.spawn(move || interroger(u))).collect();
        t.into_iter().filter_map(|t| t.join().ok().flatten()).collect()
    });
    assembler(files, reponses)
}

fn assembler(files: Vec<File>, reponses: Vec<Reponse>) -> Vec<Imprimante> {
    let mut sortie = Vec::new();
    let mut uniques: Vec<Reponse> = Vec::new();
    for r in reponses {
        // Même imprimante trouvée par deux chemins : une seule fois
        if r.uuid.is_empty() || !uniques.iter().any(|u| u.uuid == r.uuid) {
            uniques.push(r);
        }
    }
    let est = |f: &File, r: &Reponse| {
        f.uri == r.uri
            || (!r.uuid.is_empty() && f.uri.contains(r.uuid.trim_start_matches("urn:uuid:")))
            || (!r.modele.is_empty() && !f.uri.starts_with("ipp") && simple(&f.nom) == simple(&r.modele))
    };
    for r in &uniques {
        let nom = files.iter().find(|f| est(f, r)).map(|f| if f.info.is_empty() { f.nom.clone() } else { f.info.clone() });
        sortie.push(Imprimante {
            nom: nom.unwrap_or_else(|| if r.modele.is_empty() { "Imprimante".into() } else { r.modele.clone() }),
            source: if r.cartouches.is_empty() { Source::Rien("Cette imprimante ne donne pas son niveau d'encre.") } else { Source::Direct },
            cartouches: r.cartouches.clone(),
        });
    }
    for f in files.iter().filter(|f| !uniques.iter().any(|r| est(f, r))) {
        let source = if !f.cartouches.is_empty() {
            Source::Ancien(if f.date > 0 { date(f.date) } else { "date inconnue".into() })
        } else if f.uri.starts_with("ipp") {
            Source::Rien("Ne répond pas : éteinte, ou sur un autre réseau.")
        } else {
            Source::Rien("Cette imprimante ne donne pas son niveau d'encre.")
        };
        sortie.push(Imprimante { nom: if f.info.is_empty() { f.nom.clone() } else { f.info.clone() }, source, cartouches: f.cartouches.clone() });
    }
    sortie.sort_by_key(|i| match i.source {
        Source::Direct => 0,
        Source::Ancien(_) => 1,
        Source::Rien(_) => 2,
    });
    sortie
}

#[cfg(test)]
mod essais {
    use super::*;

    fn xml(groupe: &str) -> String {
        format!("<?xml version=\"1.0\"?>\n<plist version=\"1.0\">\n<dict>\n<key>Tests</key>\n<array>\n<dict>\n<key>Successful</key>\n<true />\n<key>ResponseAttributes</key>\n<array>\n<dict>\n<key>attributes-charset</key>\n<string>utf-8</string>\n</dict>\n{groupe}</array>\n</dict>\n</array>\n</dict>\n</plist>")
    }

    #[test]
    fn canon_deux_cartouches() {
        let x = xml("<dict><key>printer-is-shared</key><true /><key>marker-names</key><array><string>Color</string><string>Black</string></array><key>marker-colors</key><array><string>#00CFFF#F200FF#FFDA00</string><string>#000000</string></array><key>marker-low-levels</key><array><integer>15</integer><integer>15</integer></array><key>marker-levels</key><array><integer>15</integer><integer>80</integer></array></dict>");
        let c = cartouches(&reponses(&x)[0]);
        assert_eq!((c[0].nom.as_str(), c[0].niveau, c[0].couleurs.len()), ("Couleur", 15, 3));
        assert!(c[0].a_changer() && !c[1].a_changer());
        assert_eq!(c[1].nom, "Noir");
    }

    #[test]
    fn une_seule_cartouche_et_niveau_inconnu() {
        let x = xml("<dict><key>marker-names</key><string>Toner &amp; tambour</string><key>marker-levels</key><integer>-2</integer></dict>");
        let c = cartouches(&reponses(&x)[0]);
        assert_eq!(c[0].nom, "Toner & tambour");
        assert!(!c[0].a_changer());
    }

    #[test]
    fn reponse_vide_ou_coupee() {
        assert!(reponses("").is_empty());
        assert!(reponses("<plist><dict><key>Tests</key><array><dict>").is_empty());
    }

    #[test]
    fn pas_de_doublon() {
        let f = |nom: &str, uri: &str| File { nom: nom.into(), info: nom.into(), uri: uri.into(), ..Default::default() };
        let r = |uri: &str| Reponse { uri: uri.into(), uuid: "urn:uuid:1".into(), modele: "Canon TS3300 series".into(), cartouches: vec![Cartouche { nom: "Noir".into(), niveau: 50, bas: 15, couleurs: vec![], usagee: false }] };
        let s = assembler(vec![f("Canon_Salon", "ipp://a/ipp/print"), f("Canon_TS3300_series", "implicitclass://Canon_TS3300_series/")], vec![r("ipp://a/ipp/print"), r("ipps://a/ipp/print")]);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].nom.as_str(), &s[0].source), ("Canon_Salon", &Source::Direct));
    }

    #[test]
    fn eteinte_garde_les_anciens_chiffres() {
        let mut f = File { nom: "A".into(), uri: "ipp://a/".into(), date: 1797870047, ..Default::default() };
        assert!(matches!(assembler(vec![f.clone()], vec![])[0].source, Source::Rien(_)));
        f.cartouches = vec![Cartouche { nom: "Noir".into(), niveau: 50, bas: 15, couleurs: vec![], usagee: false }];
        assert!(matches!(assembler(vec![f], vec![])[0].source, Source::Ancien(_)));
    }
}
