//! Recto verso, même sur une imprimante qui n'imprime que d'un côté :
//! d'abord les pages impaires, puis on retourne le tas, puis les pages paires.

use crate::encre;
use flate2::{write::ZlibEncoder, Compression};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Réglage gardé pour chaque imprimante, si l'autre côté sort mal
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Reglage {
    pub inverse: bool,
    pub tourne: bool,
}

/// Premier côté parti, l'autre reste à faire
#[derive(Clone, Debug)]
pub struct Suite {
    pub file: String,
    pub pdf: PathBuf,
    pub pages: usize,
    pub exemplaires: u32,
    pub options: Vec<String>,
    pub travail: String,
}

impl Suite {
    pub fn feuilles(&self) -> usize {
        self.pages.div_ceil(2) * self.exemplaires as usize
    }
}

pub enum Depart {
    /// Tout est parti d'un coup
    Fait(String),
    Tourner(Suite),
}

fn dossier() -> Result<PathBuf, String> {
    let d = crate::scan::dossier_travail().with_file_name("recto-verso");
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

fn qpdf(a: &[String]) -> Result<String, String> {
    let o = Command::new("qpdf").args(a).output().map_err(|e| format!("qpdf : {e}"))?;
    // 3 = fait, avec des avertissements
    if matches!(o.status.code(), Some(0 | 3)) {
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        Err(format!("document illisible ({})", String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("").trim()))
    }
}

/// Document en PDF : tel quel, ou converti par LibreOffice. Faux = image, donc une seule page.
fn en_pdf(doc: &Path, sortie: &Path) -> Result<bool, String> {
    let mut debut = Vec::new();
    fs::File::open(doc).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 8), &mut debut)).map_err(|e| e.to_string())?;
    if debut.starts_with(b"%PDF-") {
        fs::copy(doc, sortie).map_err(|e| e.to_string())?;
        return Ok(true);
    }
    if [&b"\x89PNG"[..], b"\xff\xd8\xff", b"GIF8", b"II*\0", b"MM\0*"].iter().any(|m| debut.starts_with(m)) {
        return Ok(false);
    }
    let refus = "ce document ne peut pas être mis en recto verso. Enregistrez-le d'abord en PDF.";
    let d = sortie.with_file_name("conversion");
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    // Profil à part : marche même si LibreOffice est déjà ouvert
    let o = Command::new("timeout")
        .args(["120", "soffice", &format!("-env:UserInstallation=file://{}", d.join("profil").display()), "--headless", "--convert-to", "pdf", "--outdir"])
        .arg(&d)
        .arg(doc)
        .output();
    let fait = o.is_ok().then(|| d.join(doc.file_stem().unwrap_or_default())).map(|p| PathBuf::from(format!("{}.pdf", p.display())));
    let r = match fait {
        Some(p) if p.is_file() => fs::rename(p, sortie).map(|_| true).map_err(|e| e.to_string()),
        _ => Err(refus.into()),
    };
    let _ = fs::remove_dir_all(&d);
    r
}

/// PDF A4, une page par image (page blanche si `None`)
pub fn pdf_images(images: &[Option<&Path>], sortie: &Path) -> Result<(), String> {
    let mut o: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut places = Vec::new();
    let mut objet = |o: &mut Vec<u8>, tete: String, flux: Option<&[u8]>| {
        places.push(o.len());
        o.extend(format!("{} 0 obj\n", places.len()).bytes());
        o.extend(tete.bytes());
        if let Some(f) = flux {
            o.extend(b"\nstream\n");
            o.extend(f);
            o.extend(b"\nendstream");
        }
        o.extend(b"\nendobj\n");
    };
    let n = images.len();
    objet(&mut o, "<< /Type /Catalog /Pages 2 0 R >>".into(), None);
    let enfants: String = (0..n).map(|i| format!("{} 0 R ", 3 + i * 3)).collect();
    objet(&mut o, format!("<< /Type /Pages /Count {n} /Kids [ {enfants}] >>"), None);
    for (i, image) in images.iter().enumerate() {
        let (page, contenu, dessin) = (3 + i * 3, 4 + i * 3, 5 + i * 3);
        objet(&mut o, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {contenu} 0 R /Resources << /XObject << /I {dessin} 0 R >> >> >>"), None);
        debug_assert_eq!(page + 2, dessin);
        let (mut l, mut h, mut gris, mut pixels) = (1, 1, true, vec![255u8]);
        if let Some(p) = image {
            let im = image::open(p).map_err(|e| e.to_string())?;
            (l, h) = (im.width(), im.height());
            gris = !im.color().has_color();
            pixels = if gris { im.to_luma8().into_raw() } else { im.to_rgb8().into_raw() };
        }
        let e = (595.0 / l as f64).min(842.0 / h as f64);
        let (w, k) = (l as f64 * e, h as f64 * e);
        let c = format!("q {w:.2} 0 0 {k:.2} {:.2} {:.2} cm /I Do Q", (595.0 - w) / 2.0, (842.0 - k) / 2.0);
        objet(&mut o, format!("<< /Length {} >>", c.len()), Some(c.as_bytes()));
        let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
        z.write_all(&pixels).map_err(|e| e.to_string())?;
        let z = z.finish().map_err(|e| e.to_string())?;
        let couleur = if gris { "DeviceGray" } else { "DeviceRGB" };
        objet(&mut o, format!("<< /Type /XObject /Subtype /Image /Width {l} /Height {h} /BitsPerComponent 8 /ColorSpace /{couleur} /Filter /FlateDecode /Length {} >>", z.len()), Some(&z));
    }
    let table = o.len();
    o.extend(format!("xref\n0 {}\n0000000000 65535 f \n", places.len() + 1).bytes());
    for p in &places {
        o.extend(format!("{p:010} 00000 n \n").bytes());
    }
    o.extend(format!("trailer << /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", places.len() + 1).bytes());
    fs::write(sortie, o).map_err(|e| e.to_string())
}

/// Pages d'un côté, dans l'ordre d'impression ; `None` = page blanche.
/// Les exemplaires sont rangés l'un après l'autre, pour que les deux côtés se suivent.
fn cote(pages: usize, exemplaires: u32, verso: bool, inverse: bool) -> Vec<Option<usize>> {
    let mut un: Vec<Option<usize>> = (0..pages.div_ceil(2))
        .map(|f| if verso { Some(2 * f + 2).filter(|p| *p <= pages) } else { Some(2 * f + 1) })
        .collect();
    if inverse {
        un.reverse();
    }
    (0..exemplaires).flat_map(|_| un.clone()).collect()
}

fn faire_cote(pdf: &Path, liste: &[Option<usize>], tourne: bool, sortie: &Path) -> Result<(), String> {
    let blanche = sortie.with_file_name("blanche.pdf");
    pdf_images(&[None], &blanche)?;
    let (pdf, blanche) = (pdf.display().to_string(), blanche.display().to_string());
    let mut a = vec!["--empty".to_string(), "--pages".into()];
    // Pages qui se suivent dans le même fichier : un seul morceau
    for m in liste.chunk_by(|a, b| a.is_some() == b.is_some()) {
        let p: Vec<String> = m.iter().map(|p| p.unwrap_or(1).to_string()).collect();
        a.extend([if m[0].is_some() { pdf.clone() } else { blanche.clone() }, p.join(",")]);
    }
    a.push("--".into());
    if tourne {
        a.push("--rotate=+180".into());
    }
    a.push(sortie.display().to_string());
    qpdf(&a).map(|_| ())
}

/// Lance l'impression recto verso. `sait` : l'imprimante imprime seule des deux côtés.
pub fn lancer(file: &str, sait: bool, doc: &Path, exemplaires: u32, options: Vec<String>) -> Result<Depart, String> {
    if sait {
        let mut o = options;
        o.extend(["-o".into(), "sides=two-sided-long-edge".into()]);
        crate::envoyer(file, doc, exemplaires, &o)?;
        return Ok(Depart::Fait("Envoyé à l'imprimante, qui fait elle-même le recto verso.".into()));
    }
    let d = dossier()?;
    let pdf = d.join("document.pdf");
    let une_page = "Envoyé à l'imprimante. Le document n'a qu'une page : rien à mettre au dos.";
    if !en_pdf(doc, &pdf)? {
        crate::envoyer(file, doc, exemplaires, &options)?;
        return Ok(Depart::Fait(une_page.into()));
    }
    let pages: usize = qpdf(&["--show-npages".into(), pdf.display().to_string()])?.parse().map_err(|_| "document illisible.".to_string())?;
    if pages < 2 {
        crate::envoyer(file, &pdf, exemplaires, &options)?;
        return Ok(Depart::Fait(une_page.into()));
    }
    let recto = d.join("recto.pdf");
    faire_cote(&pdf, &cote(pages, exemplaires, false, false), false, &recto)?;
    let mut o = options.clone();
    o.extend(["-o".into(), "sides=one-sided".into()]);
    let travail = crate::envoyer(file, &recto, 1, &o)?;
    Ok(Depart::Tourner(Suite { file: file.into(), pdf, pages, exemplaires, options, travail }))
}

/// Imprime l'autre côté, une fois le tas retourné
pub fn autre_cote(s: &Suite, r: Reglage) -> Result<String, String> {
    let verso = dossier()?.join("verso.pdf");
    faire_cote(&s.pdf, &cote(s.pages, s.exemplaires, true, r.inverse), r.tourne, &verso)?;
    let mut o = s.options.clone();
    o.extend(["-o".into(), "sides=one-sided".into()]);
    crate::envoyer(&s.file, &verso, 1, &o)?;
    garder(&s.file, r);
    Ok("Autre côté envoyé à l'imprimante.".into())
}

/// Attend que toutes les feuilles du premier côté soient sorties
pub fn attendre(s: &Suite) -> Result<(), String> {
    let id = s.travail.rsplit('-').next().unwrap_or("").to_string();
    let mut muet = 0;
    loop {
        match encre::etat_travail(&s.file, &id) {
            Some(9) => return Ok(()),
            Some(7) => return Err("l'impression du premier côté a été annulée.".into()),
            Some(8) => return Err("l'impression du premier côté a échoué.".into()),
            Some(_) => muet = 0,
            None => {
                muet += 1;
                if muet > 10 {
                    return Err("impossible de suivre l'impression.".into());
                }
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn fichier_reglages() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| crate::maison().join(".config"));
    base.join("gestionnaire-impression/recto-verso")
}

fn lire_reglage(t: &str, file: &str) -> Reglage {
    t.lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(n, _)| *n == file)
        .map(|(_, r)| Reglage { inverse: r.contains("inverse"), tourne: r.contains("tourne") })
        .unwrap_or_default()
}

pub fn reglage(file: &str) -> Reglage {
    lire_reglage(&fs::read_to_string(fichier_reglages()).unwrap_or_default(), file)
}

pub fn garder(file: &str, r: Reglage) {
    let f = fichier_reglages();
    let avant = fs::read_to_string(&f).unwrap_or_default();
    if lire_reglage(&avant, file) == r {
        return;
    }
    let mut t: String = avant.lines().filter(|l| l.split('\t').next() != Some(file)).map(|l| format!("{l}\n")).collect();
    t += &format!("{file}\t{} {}\n", if r.inverse { "inverse" } else { "" }, if r.tourne { "tourne" } else { "" });
    if let Some(d) = f.parent() {
        let _ = fs::create_dir_all(d);
    }
    let _ = fs::write(f, t);
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn ordre_des_pages() {
        assert_eq!(cote(5, 1, false, false), [Some(1), Some(3), Some(5)]);
        assert_eq!(cote(5, 1, true, false), [Some(2), Some(4), None]);
        assert_eq!(cote(5, 1, true, true), [None, Some(4), Some(2)]);
        // Deux exemplaires : la feuille n° i a toujours son bon verso
        let (r, v) = (cote(4, 2, false, false), cote(4, 2, true, false));
        assert!(r.iter().zip(&v).all(|(a, b)| b.unwrap() == a.unwrap() + 1));
        // Ordre inversé : la dernière feuille passe la première
        let v = cote(4, 2, true, true);
        assert!(r.iter().rev().zip(&v).all(|(a, b)| b.unwrap() == a.unwrap() + 1));
    }

    #[test]
    fn reglages_lus() {
        let t = "A\tinverse \nB\t tourne\n";
        assert_eq!(lire_reglage(t, "A"), Reglage { inverse: true, tourne: false });
        assert_eq!(lire_reglage(t, "B"), Reglage { inverse: false, tourne: true });
        assert_eq!(lire_reglage(t, "C"), Reglage::default());
    }

    #[test]
    fn pdf_et_cotes() {
        let d = std::env::temp_dir().join(format!("gi-rv-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let mut im = Vec::new();
        for i in 0..3u8 {
            let p = d.join(format!("{i}.png"));
            image::RgbImage::from_pixel(60, 80, image::Rgb([i * 100, 0, 50])).save(&p).unwrap();
            im.push(p);
        }
        let pdf = d.join("a.pdf");
        pdf_images(&im.iter().map(|p| Some(p.as_path())).collect::<Vec<_>>(), &pdf).unwrap();
        qpdf(&["--check".into(), pdf.display().to_string()]).unwrap();
        let s = d.join("v.pdf");
        faire_cote(&pdf, &cote(3, 2, true, false), true, &s).unwrap();
        assert_eq!(qpdf(&["--show-npages".into(), s.display().to_string()]).unwrap(), "4");
        fs::remove_dir_all(d).unwrap();
    }

    /// Fausse imprimante d'un seul côté : GI_FILE1=nom
    #[test]
    fn deux_passages_factices() {
        let Ok(f) = std::env::var("GI_FILE1") else { return };
        let d = std::env::temp_dir().join(format!("gi-rv2-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let pdf = d.join("a.pdf");
        pdf_images(&[None, None, None], &pdf).unwrap();
        let sait = encre::files().iter().find(|x| x.nom == f).unwrap().recto_verso;
        assert!(!sait);
        let Depart::Tourner(s) = lancer(&f, sait, &pdf, 2, vec![]).unwrap() else { panic!("devait demander de tourner") };
        assert_eq!((s.pages, s.feuilles()), (3, 4));
        let t = std::time::Instant::now();
        attendre(&s).unwrap();
        println!("sorti en {:?}", t.elapsed());
        println!("{}", autre_cote(&s, Reglage::default()).unwrap());
        fs::write(d.join("t.txt"), "bonjour").unwrap();
        assert!(matches!(lancer(&f, false, &d.join("t.txt"), 1, vec![]).unwrap(), Depart::Fait(_)));
        let i = d.join("i.png");
        image::GrayImage::new(9, 9).save(&i).unwrap();
        assert!(matches!(lancer(&f, false, &i, 1, vec![]).unwrap(), Depart::Fait(_)));
        fs::remove_dir_all(d).unwrap();
    }
}
