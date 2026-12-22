//! Numérisation : pages, nettoyage, reconnaissance du texte, PDF et nom du document.

use crate::rectoverso::Depart;
use eframe::egui::ColorImage;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender};

#[derive(Clone, Debug, PartialEq)]
pub struct Scanner {
    pub adresse: String,
    pub nom: String,
}

pub enum Msg {
    Journal(String),
    Page(PathBuf, ColorImage),
    /// Page numérisée : en faut-il une autre ?
    Encore(usize),
    Fini(PathBuf, String),
    Echec(String),
}

fn ip(t: &str) -> Option<&str> {
    t.split(|c: char| !(c.is_ascii_digit() || c == '.')).find(|m| m.split('.').count() == 4 && m.split('.').all(|n| n.parse::<u8>().is_ok()))
}

fn lire_liste(t: &str) -> Vec<Scanner> {
    let mut l: Vec<(Option<String>, Scanner)> = Vec::new();
    for ligne in t.lines() {
        let Some((_, r)) = ligne.split_once("device `") else { continue };
        let Some((adresse, r)) = r.split_once('\'') else { continue };
        if adresse.starts_with("v4l") {
            continue; // webcam
        }
        let nom = r.trim_start().trim_start_matches("is a ").replace('_', " ");
        let nom = nom.trim_start_matches("eSCL ").split(" ip=").next().unwrap_or("").to_string();
        let nom = nom.trim_end_matches(" platen scanner").trim_end_matches(" all-in-one").to_string();
        let i = ip(ligne).map(String::from);
        let s = Scanner { adresse: adresse.into(), nom };
        // Même appareil annoncé par deux pilotes : une seule fois, airscan de préférence
        match l.iter_mut().find(|(j, _)| i.is_some() && *j == i) {
            Some((_, d)) if s.adresse.starts_with("airscan") => *d = s,
            Some(_) => {}
            None => l.push((i, s)),
        }
    }
    l.into_iter().map(|(_, s)| s).collect()
}

pub fn scanners() -> Vec<Scanner> {
    Command::new("timeout")
        .args(["45", "scanimage", "-L"])
        .output()
        .map(|o| lire_liste(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

fn numeriser(s: &Scanner, sortie: &Path, options: &[&str]) -> Result<(), String> {
    let f = fs::File::create(sortie).map_err(|e| e.to_string())?;
    let o = Command::new("scanimage")
        .args(["-d", &s.adresse, "--format=png"])
        .args(options)
        .stdout(f)
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("scanimage : {e}"))?;
    if o.status.success() && fs::metadata(sortie).map(|m| m.len() > 0).unwrap_or(false) {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
    }
}

/// Gris et contraste renforcé, pour mieux lire le texte
fn nettoyer(page: &Path) -> Result<(), String> {
    let mut g = image::open(page).map_err(|e| e.to_string())?.to_luma8();
    let n = g.as_raw().len().max(1) as f64;
    let moyenne = (g.as_raw().iter().map(|p| *p as f64).sum::<f64>() / n).round() as f32;
    for p in g.iter_mut() {
        *p = (moyenne + 2.5 * (*p as f32 - moyenne)).clamp(0.0, 255.0) as u8;
    }
    g.save(page).map_err(|e| e.to_string())
}

fn apercu(page: &Path) -> Result<ColorImage, String> {
    let i = image::open(page).map_err(|e| e.to_string())?.thumbnail(900, 1200).to_rgb8();
    Ok(ColorImage::from_rgb([i.width() as usize, i.height() as usize], i.as_raw()))
}

/// Titre = ligne écrite le plus gros sur la première page
fn titre(tsv: &str) -> String {
    let mut lignes: BTreeMap<(u32, u32, u32), (Vec<&str>, f32)> = BTreeMap::new();
    for l in tsv.lines().skip(1) {
        let c: Vec<&str> = l.split('\t').collect();
        if c.len() < 12 || c[1] != "1" || c[11].trim().chars().count() < 3 {
            continue;
        }
        let n = |i: usize| c[i].parse::<u32>().unwrap_or(0);
        let e = lignes.entry((n(2), n(3), n(4))).or_default();
        e.0.push(c[11].trim());
        e.1 += n(9) as f32;
    }
    let mut mieux = ("", 0.0);
    let textes: Vec<(String, f32)> = lignes.values().map(|(m, h)| (m.join(" "), h / m.len() as f32)).collect();
    for (t, h) in &textes {
        if *h > mieux.1 && t.chars().any(char::is_alphanumeric) {
            mieux = (t, *h);
        }
    }
    let propre: String = mieux.0.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect();
    let propre: String = propre.split_whitespace().collect::<Vec<_>>().join("_").chars().take(50).collect();
    if propre.is_empty() { "Document_Scanné".into() } else { propre }
}

fn commande(c: &mut Command) -> Result<(), String> {
    let nom = c.get_program().to_string_lossy().into_owned();
    let o = c.output().map_err(|e| format!("{nom} : {e}"))?;
    if o.status.success() { Ok(()) } else { Err(format!("{nom} : {}", String::from_utf8_lossy(&o.stderr).trim())) }
}

/// Fait le PDF (et le ZIP à partir de 2 pages) ; rend le fichier et le nom proposé.
fn document(dossier: &Path, pages: &[PathBuf], nettoie: bool, dire: &dyn Fn(String)) -> Result<(PathBuf, String), String> {
    if nettoie {
        dire("Nettoyage des images…".into());
        for p in pages {
            if let Err(e) = nettoyer(p) {
                dire(format!("Avertissement : page non nettoyée ({e})"));
            }
        }
    }
    dire("Lecture du texte, cela peut prendre un moment…".into());
    let liste = dossier.join("liste.txt");
    let texte: String = pages.iter().map(|p| format!("{}\n", p.display())).collect();
    fs::write(&liste, texte).map_err(|e| e.to_string())?;
    let base = dossier.join("document");
    commande(Command::new("tesseract").arg(&liste).arg(&base).args(["-l", "fra+eng", "pdf", "tsv"]))?;
    let mut pdf = dossier.join("document.pdf");

    dire("Réduction de la taille du PDF…".into());
    let petit = dossier.join("document_petit.pdf");
    let r = commande(
        Command::new("gs")
            .args(["-sDEVICE=pdfwrite", "-dCompatibilityLevel=1.4", "-dPDFSETTINGS=/ebook", "-dNOPAUSE", "-dQUIET", "-dBATCH", "-dSAFER"])
            .arg(format!("-sOutputFile={}", petit.display()))
            .arg(&pdf),
    );
    let taille = |p: &Path| fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    match r {
        Ok(()) if taille(&petit) > 0 && taille(&petit) < taille(&pdf) => pdf = petit,
        Ok(()) => {}
        Err(e) => dire(format!("Avertissement : PDF gardé en grande taille ({e})")),
    }

    let t = titre(&fs::read_to_string(dossier.join("document.tsv")).unwrap_or_default());
    let d = Command::new("date").arg("+%Y%m%d_%H%M").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let nom = format!("{t}_{d}");
    if pages.len() < 2 {
        return Ok((pdf, format!("{nom}.pdf")));
    }
    let chemin = dossier.join("document.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&chemin).map_err(|e| e.to_string())?);
    z.start_file(format!("{nom}.pdf"), zip::write::SimpleFileOptions::default()).map_err(|e| e.to_string())?;
    z.write_all(&fs::read(&pdf).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    z.finish().map_err(|e| e.to_string())?;
    Ok((chemin, format!("{nom}.zip")))
}

pub fn dossier_travail() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| crate::maison().join(".cache"));
    base.join("gestionnaire-impression/scans")
}

/// Tout le travail, page par page ; `suite` dit s'il y a une autre page.
pub fn travailler(s: Scanner, nettoie: bool, dire: &dyn Fn(Msg), suite: Receiver<bool>) {
    let d = dossier_travail();
    let r = (|| -> Result<(PathBuf, String), String> {
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        let mut pages = Vec::new();
        loop {
            let n = pages.len() + 1;
            let p = d.join(format!("page_{n:03}.png"));
            dire(Msg::Journal(format!("Numérisation de la page {n}…")));
            if let Err(e) = numeriser(&s, &p, &["--resolution=300", "--mode=Color"]) {
                dire(Msg::Journal(format!("Nouvel essai avec les réglages de l'appareil ({e})")));
                if let Err(e) = numeriser(&s, &p, &[]) {
                    let _ = fs::remove_file(&p);
                    if pages.is_empty() {
                        return Err(format!("la numérisation a échoué. {e}"));
                    }
                    dire(Msg::Journal(format!("La page {n} a échoué ({e}). Les pages d'avant sont gardées.")));
                    dire(Msg::Encore(pages.len()));
                    if suite.recv().unwrap_or(false) { continue } else { break }
                }
            }
            dire(Msg::Journal(format!("Page {n} numérisée.")));
            dire(Msg::Page(p.clone(), apercu(&p)?));
            pages.push(p);
            dire(Msg::Encore(n));
            if !suite.recv().unwrap_or(false) {
                break;
            }
        }
        document(&d, &pages, nettoie, &|t| dire(Msg::Journal(t)))
    })();
    dire(match r {
        Ok((f, n)) => Msg::Fini(f, n),
        Err(e) => Msg::Echec(e),
    });
}

/// Numérise un côté pour la photocopie
pub fn face(s: &Scanner, nom: &str, noir: bool) -> Result<PathBuf, String> {
    let d = dossier_travail().with_file_name("photocopies");
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let p = d.join(format!("{nom}-{}.png", std::process::id()));
    let mode = if noir { "--mode=Gray" } else { "--mode=Color" };
    if numeriser(s, &p, &["--resolution=300", mode]).is_err() {
        numeriser(s, &p, &[]).map_err(|e| {
            let _ = fs::remove_file(&p);
            format!("la numérisation a échoué. {e}")
        })?;
    }
    if noir {
        image::open(&p).map_err(|e| e.to_string())?.to_luma8().save(&p).map_err(|e| e.to_string())?;
    }
    Ok(p)
}

fn options(noir: bool) -> Vec<String> {
    let mut o = vec!["-o", "fit-to-page"];
    if noir {
        o.extend(["-o", "print-color-mode=monochrome", "-o", "ColorModel=Gray"]);
    }
    o.into_iter().map(String::from).collect()
}

/// Photocopie d'un seul côté, en `n` exemplaires
pub fn photocopier(s: &Scanner, file: &str, n: u32, noir: bool) -> Result<String, String> {
    let p = face(s, "copie", noir)?;
    let r = crate::envoyer(file, &p, n, &options(noir));
    // lp garde sa propre copie
    let _ = fs::remove_file(&p);
    r.map(|_| crate::envoye(n))
}

/// Deuxième côté de la feuille, puis impression recto verso
pub fn photocopier_verso(s: &Scanner, recto: &Path, file: &str, sait: bool, n: u32, noir: bool) -> Result<Depart, String> {
    let verso = face(s, "verso", noir)?;
    let pdf = verso.with_extension("pdf");
    let r = crate::rectoverso::pdf_images(&[Some(recto), Some(&verso)], &pdf).and_then(|_| crate::rectoverso::lancer(file, sait, &pdf, n, options(noir)));
    for f in [recto, &verso, &pdf] {
        let _ = fs::remove_file(f);
    }
    r
}

pub fn lancer(s: Scanner, nettoie: bool, tx: Sender<Msg>, suite: Receiver<bool>, reveil: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        travailler(s, nettoie, &|m| {
            let _ = tx.send(m);
            reveil();
        }, suite);
    });
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn liste_sans_webcam_ni_doublon() {
        let l = lire_liste("device `v4l:/dev/video0' is a Noname USB webcam\ndevice `escl:https://192.168.1.10:443' is a Canon TS3300 series platen scanner\ndevice `airscan:e0:Canon TS3300 series' is a eSCL Canon TS3300 series ip=192.168.1.10\ndevice `hpaio:/net/Deskjet_F4500_series?ip=192.168.1.12' is a Hewlett-Packard Deskjet_F4500_series all-in-one\n");
        let n: Vec<_> = l.iter().map(|s| s.nom.as_str()).collect();
        assert_eq!(n, ["Canon TS3300 series", "Hewlett-Packard Deskjet F4500 series"]);
        assert!(l[0].adresse.starts_with("airscan"));
    }

    #[test]
    fn titre_le_plus_gros() {
        let t = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n5\t1\t1\t1\t1\t1\t0\t0\t9\t20\t90\tpetit\n5\t1\t2\t1\t1\t1\t0\t0\t9\t60\t90\tFacture\n5\t1\t2\t1\t1\t2\t0\t0\t9\t60\t90\td'eau/2026\n5\t2\t1\t1\t1\t1\t0\t0\t9\t99\t90\tPageDeux\n";
        assert_eq!(titre(t), "Facture_deau2026");
        assert_eq!(titre(""), "Document_Scanné");
    }

    /// Scanner factice de SANE et file d'essai : GI_FILE=nom
    #[test]
    fn photocopie_factice() {
        let Ok(f) = std::env::var("GI_FILE") else { return };
        let s = Scanner { adresse: "test:0".into(), nom: "essai".into() };
        println!("{:?}", photocopier(&s, &f, 3, true).unwrap());
        println!("{:?}", photocopier(&s, &f, 2, false).unwrap());
        for sait in [false, true] {
            let r = face(&s, "recto", true).unwrap();
            let d = photocopier_verso(&s, &r, &f, sait, 2, true).unwrap();
            assert_eq!(matches!(d, Depart::Tourner(_)), !sait);
            assert!(!r.exists());
        }
        assert!(photocopier(&s, "file_qui_n_existe_pas", 1, false).is_err());
    }

    /// Une vraie page fabriquée, avec tesseract et gs. GI_PAGE=image.png
    #[test]
    fn document_complet() {
        let Some(img) = std::env::var_os("GI_PAGE") else { return };
        let d = std::env::temp_dir().join(format!("gi-essai-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p: Vec<PathBuf> = (1..3).map(|i| d.join(format!("page_{i}.png"))).collect();
        for q in &p {
            fs::copy(&img, q).unwrap();
        }
        let (f, n) = document(&d, &p[..1], true, &|t| println!("{t}")).unwrap();
        println!("{n} {}", fs::metadata(&f).unwrap().len());
        assert!(n.ends_with(".pdf") && n.starts_with("Facture"));
        let (f, n) = document(&d, &p, true, &|_| {}).unwrap();
        assert!(n.ends_with(".zip"));
        assert_eq!(zip::ZipArchive::new(fs::File::open(f).unwrap()).unwrap().len(), 1);
        fs::remove_dir_all(d).unwrap();
    }
}
