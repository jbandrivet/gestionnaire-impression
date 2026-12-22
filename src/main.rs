//! Gestionnaire Impression : niveaux d'encre, numérisation et impression.

mod encre;
mod imprimantes;
mod maj;
mod rectoverso;
mod scan;
mod theme;

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui};
use encre::{Cartouche, File, Imprimante, Source};
use imprimantes::Trouvee;
use rectoverso::{Depart, Reglage, Suite};
use scan::{Msg, Scanner};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use theme::{bouton, degrade, police, police_gras, BLANC, BORD, BRUN_FONCE, FOND, FOND2, GRIS, ROUGE, SEL, TEXTE, VERT};

const NOM: &str = "Gestionnaire Impression";
const APP: &str = "gestionnaire-impression";
const RELIRE: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, PartialEq)]
enum Onglet {
    Encre,
    Copie,
    Scan,
    Impression,
    Imprimantes,
}

/// Résultats des travaux faits à côté de la fenêtre
enum Retour {
    Encre(Vec<Imprimante>, String),
    Scanners(Vec<Scanner>),
    Files(Vec<File>, Option<String>),
    Trouvees(Vec<Trouvee>),
    /// Ajout ou suppression finis
    Gestion(Result<String, String>),
    Document(PathBuf),
    Range(Result<Option<PathBuf>, String>),
    Imprime(Result<String, String>),
    /// Impression partie ; vrai = depuis la photocopie
    Parti(bool, Result<Depart, String>),
    /// Premier côté de la feuille à photocopier
    Face(Result<PathBuf, String>),
    /// Les feuilles du premier côté sont sorties (ou non)
    Sorti(String, Result<(), String>),
}

struct Appli {
    onglet: Onglet,
    tx: Sender<Retour>,
    rx: Receiver<Retour>,

    encre: Vec<Imprimante>,
    encre_heure: String,
    encre_lu: Option<Instant>,
    encre_cours: bool,

    scanners: Option<Vec<Scanner>>,
    scanner: usize,
    nettoie: bool,
    scan: Option<(Receiver<Msg>, Sender<bool>)>,
    question: Option<usize>,
    journal: String,
    apercu: Option<(PathBuf, TextureHandle)>,
    /// Document prêt, pas encore enregistré
    pret: Option<(PathBuf, String)>,
    dialogue: bool,
    enregistre: Option<PathBuf>,

    files: Vec<File>,
    file: usize,
    document: String,
    imprime_cours: bool,
    message: Option<(String, Color32)>,
    exemplaires: u32,
    recto_verso: bool,
    /// Premier côté imprimé, tas à retourner
    suite: Option<Suite>,
    sorti: bool,
    reglage: Reglage,

    copies: u32,
    copie_noir: bool,
    copie_cours: bool,
    copie_deux: bool,
    /// Premier côté numérisé, l'autre reste à faire
    face: Option<PathBuf>,
    copie_message: Option<(String, Color32)>,

    maj: Option<Receiver<maj::Message>>,
    note_maj: Option<String>,

    trouvees: Option<Vec<Trouvee>>,
    recherche: bool,
    adresse: String,
    gestion_cours: bool,
    gestion_message: Option<(String, Color32)>,
    /// Suppression à confirmer
    a_supprimer: Option<String>,
}

pub fn maison() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
}

fn sortie(c: &str, a: &[&str]) -> String {
    Command::new(c).args(a).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

fn ouvrir(p: &Path) {
    if let Ok(mut c) = Command::new("xdg-open").arg(p).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        std::thread::spawn(move || c.wait());
    }
}

/// Fenêtre de choix de fichier ; rien si annulé
fn zenity(a: &[&str]) -> Result<Option<PathBuf>, String> {
    let o = Command::new("zenity").arg("--file-selection").args(a).output().map_err(|e| format!("zenity : {e}"))?;
    let t = String::from_utf8_lossy(&o.stdout).trim_end_matches('\n').to_string();
    Ok(if o.status.success() && !t.is_empty() { Some(t.into()) } else { None })
}

fn enregistrer(source: &Path, nom: &str) -> Result<Option<PathBuf>, String> {
    let docs = sortie("xdg-user-dir", &["DOCUMENTS"]);
    let docs = if docs.is_empty() || Path::new(&docs) == maison() { maison().join("Documents") } else { docs.into() };
    let d = docs.join("Scans");
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let propose = format!("--filename={}", d.join(nom).display());
    let Some(mut cible) = zenity(&["--save", "--confirm-overwrite", "--title=Enregistrer le document numérisé", &propose])? else { return Ok(None) };
    ranger(source, &mut cible)?;
    Ok(Some(cible))
}

/// Copie puis enlève l'original, en remettant l'extension si elle manque
fn ranger(source: &Path, cible: &mut PathBuf) -> Result<(), String> {
    let ext = source.extension().unwrap_or_default().to_string_lossy().into_owned();
    if !cible.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(&ext)) {
        let mut n = cible.as_os_str().to_owned();
        n.push(format!(".{ext}"));
        *cible = n.into();
        if cible.exists() {
            return Err(format!("{} existe déjà.", cible.display()));
        }
    }
    std::fs::copy(source, &*cible).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(source);
    Ok(())
}

/// Envoie à l'imprimante ; rend le nom du travail
pub fn envoyer(file: &str, doc: &Path, n: u32, options: &[String]) -> Result<String, String> {
    let o = Command::new("lp")
        .args(["-d", file, "-n", &n.to_string()])
        .args(options)
        .arg("--")
        .arg(doc)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("lp : {e}"))?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
    }
    let t = String::from_utf8_lossy(&o.stdout).into_owned();
    Ok(t.split("request id is ").nth(1).and_then(|r| r.split_whitespace().next()).unwrap_or("").to_string())
}

fn envoye(n: u32) -> String {
    if n > 1 { format!("Envoyé à l'imprimante en {n} exemplaires.") } else { "Envoyé à l'imprimante.".into() }
}

impl Appli {
    fn nouveau(cc: &eframe::CreationContext<'_>) -> Self {
        theme::installer(&cc.egui_ctx);
        let (tx, rx) = channel();
        let mut a = Appli {
            onglet: match std::env::args().nth(1).as_deref() {
                Some("--photocopier") => Onglet::Copie,
                Some("--numeriser") => Onglet::Scan,
                Some("--imprimer") => Onglet::Impression,
                Some("--imprimantes") => Onglet::Imprimantes,
                _ => Onglet::Encre,
            },
            tx,
            rx,
            encre: vec![],
            encre_heure: String::new(),
            encre_lu: None,
            encre_cours: false,
            scanners: None,
            scanner: 0,
            nettoie: true,
            scan: None,
            question: None,
            journal: String::new(),
            apercu: None,
            pret: None,
            dialogue: false,
            enregistre: None,
            files: vec![],
            file: 0,
            document: String::new(),
            imprime_cours: false,
            message: None,
            exemplaires: 1,
            recto_verso: false,
            suite: None,
            sorti: false,
            reglage: Reglage::default(),
            copies: 1,
            copie_noir: true,
            copie_cours: false,
            copie_deux: false,
            face: None,
            copie_message: None,
            maj: maj::chercher(cc.egui_ctx.clone()),
            note_maj: None,
            trouvees: None,
            recherche: false,
            adresse: String::new(),
            gestion_cours: false,
            gestion_message: None,
            a_supprimer: None,
        };
        a.lire_encre(&cc.egui_ctx);
        a.chercher_scanners(&cc.egui_ctx);
        a.lire_files(&cc.egui_ctx);
        // Compilation d'essai seulement : montre l'écran « retourner le papier »
        #[cfg(debug_assertions)]
        if std::env::var_os("GI_TOURNER").is_some() {
            a.suite = Some(Suite { file: "essai".into(), pdf: "/".into(), pages: 7, exemplaires: 1, options: vec![], travail: String::new() });
            a.sorti = true;
        }
        a
    }

    fn a_cote(&self, ctx: &egui::Context, f: impl FnOnce() -> Retour + Send + 'static) {
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(f());
            c.request_repaint();
        });
    }

    fn lire_files(&self, ctx: &egui::Context) {
        self.a_cote(ctx, || {
            let defaut = Command::new("lpstat").arg("-d").env("LC_ALL", "C").output().ok().and_then(|o| {
                String::from_utf8_lossy(&o.stdout).split_once(": ").map(|(_, n)| n.trim().to_string())
            });
            Retour::Files(encre::files(), defaut)
        });
    }

    fn gerer(&mut self, ctx: &egui::Context, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        self.gestion_cours = true;
        self.gestion_message = None;
        self.a_cote(ctx, move || Retour::Gestion(f()));
    }

    fn lire_encre(&mut self, ctx: &egui::Context) {
        self.encre_cours = true;
        self.a_cote(ctx, || Retour::Encre(encre::lire(), sortie("date", &["+%H:%M"])));
    }

    fn chercher_scanners(&mut self, ctx: &egui::Context) {
        self.scanners = None;
        self.a_cote(ctx, || Retour::Scanners(scan::scanners()));
    }

    fn noter(&mut self, t: &str) {
        self.journal.push_str(t);
        self.journal.push('\n');
    }

    fn demander_ou(&mut self, ctx: &egui::Context) {
        if let Some((f, n)) = self.pret.clone() {
            self.dialogue = true;
            self.a_cote(ctx, move || Retour::Range(enregistrer(&f, &n)));
        }
    }

    fn recevoir(&mut self, ctx: &egui::Context) {
        while let Ok(r) = self.rx.try_recv() {
            match r {
                Retour::Encre(l, h) => {
                    self.encre = l;
                    self.encre_heure = h;
                    self.encre_lu = Some(Instant::now());
                    self.encre_cours = false;
                }
                Retour::Scanners(l) => {
                    self.scanner = 0;
                    self.scanners = Some(l);
                }
                Retour::Files(l, d) => {
                    // Garde l'imprimante déjà choisie, sinon celle par défaut
                    let avant = self.files.get(self.file).map(|f| f.nom.clone());
                    let place = |n: &Option<String>| n.as_ref().and_then(|n| l.iter().position(|f| f.nom == *n));
                    self.file = place(&avant).or(place(&d)).unwrap_or(0);
                    self.files = l;
                }
                Retour::Trouvees(l) => {
                    self.recherche = false;
                    self.trouvees = Some(l);
                }
                Retour::Gestion(r) => {
                    self.gestion_cours = false;
                    self.trouvees = None;
                    self.gestion_message = Some(match r {
                        Ok(t) => (t, VERT),
                        Err(e) => (format!("Échec : {e}"), ROUGE),
                    });
                    self.lire_files(ctx);
                    self.lire_encre(ctx);
                }
                Retour::Document(p) => {
                    self.dialogue = false;
                    self.document = p.display().to_string();
                }
                Retour::Range(r) => {
                    self.dialogue = false;
                    match r {
                        Ok(Some(p)) => {
                            self.noter(&format!("Enregistré : {}", p.display()));
                            self.pret = None;
                            self.enregistre = Some(p);
                        }
                        Ok(None) => self.noter("Pas encore enregistré : cliquez sur « Enregistrer… » avant de numériser autre chose."),
                        Err(e) => self.noter(&format!("Enregistrement impossible : {e}")),
                    }
                }
                Retour::Imprime(r) => {
                    // Autre côté du recto verso ; en cas d'échec, on peut recommencer
                    self.imprime_cours = false;
                    self.message = Some(match r {
                        Ok(t) => {
                            self.suite = None;
                            (t, VERT)
                        }
                        Err(e) => (format!("Échec : {e}"), ROUGE),
                    });
                    self.copie_message = self.message.clone();
                }
                Retour::Parti(copie, r) => {
                    if copie {
                        self.copie_cours = false;
                        self.face = None;
                    } else {
                        self.imprime_cours = false;
                    }
                    let m = match r {
                        Ok(Depart::Fait(t)) => Some((t, VERT)),
                        Ok(Depart::Tourner(s)) => {
                            self.reglage = rectoverso::reglage(&s.file);
                            self.sorti = false;
                            self.suite = Some(s.clone());
                            self.a_cote(ctx, move || {
                                let r = rectoverso::attendre(&s);
                                Retour::Sorti(s.travail, r)
                            });
                            None
                        }
                        Err(e) => Some((format!("Échec : {e}"), ROUGE)),
                    };
                    if copie { self.copie_message = m } else { self.message = m }
                }
                Retour::Face(r) => {
                    self.copie_cours = false;
                    match r {
                        Ok(p) => self.face = Some(p),
                        Err(e) => self.copie_message = Some((format!("Échec : {e}"), ROUGE)),
                    }
                }
                Retour::Sorti(travail, r) => {
                    // Rien à dire si on a déjà continué ou abandonné
                    if self.suite.as_ref().is_some_and(|s| s.travail == travail) && !self.sorti {
                        match r {
                            Ok(()) => {
                                self.sorti = true;
                                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
                            }
                            Err(e) => {
                                self.suite = None;
                                let m = Some((format!("Échec : {e}"), ROUGE));
                                self.message = m.clone();
                                self.copie_message = m;
                            }
                        }
                    }
                }
            }
        }
        if let Some(m) = self.maj.as_ref().and_then(|r| r.try_recv().ok()) {
            self.note_maj = Some(match m {
                maj::Message::Installee(v) => format!("Version {v} installée, au prochain lancement"),
                maj::Message::NonInstallee { version, raison } => format!("Version {version} pas installée ({raison})"),
            });
            self.maj = None;
        }
        let recus: Vec<Msg> = self.scan.as_ref().map(|(r, _)| r.try_iter().collect()).unwrap_or_default();
        for m in recus {
            match m {
                Msg::Journal(t) => self.noter(&t),
                Msg::Page(p, i) => self.apercu = Some((p, ctx.load_texture("apercu", i, egui::TextureOptions::LINEAR))),
                Msg::Encore(n) => self.question = Some(n),
                Msg::Fini(f, n) => {
                    self.noter("Document prêt.");
                    self.scan = None;
                    self.pret = Some((f, n));
                    self.demander_ou(ctx);
                }
                Msg::Echec(e) => {
                    self.noter(&format!("Échec : {e}"));
                    self.scan = None;
                }
            }
        }
        if !self.encre_cours && self.encre_lu.is_some_and(|t| t.elapsed() >= RELIRE) {
            self.lire_encre(ctx);
        }
        ctx.request_repaint_after(Duration::from_secs(30));
    }

    // -----------------------------------------------------------------------
    //  Bandeau et onglets
    // -----------------------------------------------------------------------
    fn bandeau(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 84.0), Sense::hover());
        let p = ui.painter().clone();
        degrade(&p, rect, Color32::from_rgb(0x8A, 0x66, 0x45), BRUN_FONCE, 0);
        p.text(pos2(rect.left() + 18.0, rect.top() + 25.0), Align2::LEFT_CENTER, NOM, police_gras(17.0), BLANC);
        let note = self.note_maj.clone().unwrap_or_else(|| concat!("version ", env!("CARGO_PKG_VERSION")).into());
        p.text(pos2(rect.right() - 16.0, rect.top() + 25.0), Align2::RIGHT_CENTER, note, police(11.5), Color32::from_rgb(0xF0, 0xE6, 0xDA));
        let mut x = rect.left() + 14.0;
        for (o, t) in [(Onglet::Encre, "Niveaux d'encre"), (Onglet::Copie, "Photocopie"), (Onglet::Scan, "Numérisation"), (Onglet::Impression, "Impression"), (Onglet::Imprimantes, "Imprimantes")] {
            let actif = self.onglet == o;
            let f = if actif { police_gras(13.0) } else { police(13.0) };
            let l = p.layout_no_wrap(t.into(), police_gras(13.0), TEXTE).size().x + 32.0;
            let r = Rect::from_min_max(pos2(x, rect.bottom() - 32.0), pos2(x + l, rect.bottom()));
            let rep = ui.interact(r, ui.scope_id().with(t), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let coins = CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 };
            let fond = if actif { FOND } else if rep.hovered() { Color32::from_rgb(0xD9, 0xCD, 0xBF) } else { Color32::from_rgb(0xC4, 0xB5, 0xA3) };
            p.rect_filled(r, coins, fond);
            if actif {
                p.rect_filled(Rect::from_min_size(r.min, vec2(l, 3.0)), coins, SEL);
            }
            p.text(r.center(), Align2::CENTER_CENTER, t, f, TEXTE);
            if rep.clicked() {
                self.onglet = o;
            }
            x += l + 4.0;
        }
    }

    // -----------------------------------------------------------------------
    //  Encre
    // -----------------------------------------------------------------------
    fn vue_encre(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!self.encre_cours, |ui| {
                    if bouton(ui, "Actualiser", false).clicked() {
                        let c = ui.ctx().clone();
                        self.lire_encre(&c);
                    }
                });
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let t = if self.encre_cours { "Je demande aux imprimantes…".into() } else { format!("Demandé aux imprimantes à {}", self.encre_heure) };
                    ui.label(RichText::new(t).color(GRIS));
                });
            });
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.encre.is_empty() && !self.encre_cours {
                ui.label("Aucune imprimante trouvée. Vérifiez qu'elle est allumée et sur le même Wi-Fi, ou branchée en USB.");
            }
            for i in &self.encre {
                Frame::new().fill(Color32::from_rgb(0xFB, 0xFA, 0xF8)).stroke(Stroke::new(1.0, BORD)).corner_radius(4).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&i.nom).font(police_gras(14.0)));
                    match &i.source {
                        Source::Direct => {}
                        Source::Ancien(d) => {
                            ui.label(RichText::new(format!("L'imprimante ne donne pas ses chiffres en direct. Derniers connus : {d}.")).color(GRIS));
                        }
                        Source::Rien(t) => {
                            ui.label(RichText::new(*t).color(GRIS));
                        }
                    }
                    for c in &i.cartouches {
                        ui.add_space(4.0);
                        jauge(ui, c);
                    }
                });
                ui.add_space(6.0);
            }
        });
    }

    fn choix_scanner(&mut self, ui: &mut Ui, libre: bool) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.label("Scanner :");
            match &self.scanners {
                None => {
                    ui.label(RichText::new("recherche en cours…").color(GRIS));
                }
                Some(l) if l.is_empty() => {
                    ui.label(RichText::new("aucun trouvé").color(ROUGE));
                }
                Some(l) => {
                    ui.add_enabled_ui(libre, |ui| {
                        egui::ComboBox::from_id_salt("scanner").width(330.0).selected_text(&l[self.scanner].nom).show_ui(ui, |ui| {
                            for (i, s) in l.iter().enumerate() {
                                ui.selectable_value(&mut self.scanner, i, &s.nom);
                            }
                        });
                    });
                }
            }
            if self.scanners.is_some() && libre && bouton(ui, "Chercher", false).clicked() {
                self.chercher_scanners(&ctx);
            }
        });
    }

    fn choix_imprimante(&mut self, ui: &mut Ui) {
        if self.files.is_empty() {
            ui.label(RichText::new("Aucune imprimante enregistrée dans l'ordinateur.").color(GRIS));
        } else {
            egui::ComboBox::from_id_salt("file").width(380.0).selected_text(titre(&self.files[self.file])).show_ui(ui, |ui| {
                for (i, f) in self.files.iter().enumerate() {
                    ui.selectable_value(&mut self.file, i, titre(f));
                }
            });
        }
    }

    // -----------------------------------------------------------------------
    //  Photocopie
    // -----------------------------------------------------------------------
    fn vue_copie(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.suite.is_some() {
            return self.vue_tourner(ui);
        }
        let libre = !self.copie_cours && self.scan.is_none() && !self.dialogue;
        self.choix_scanner(ui, libre);
        ui.add_space(12.0);
        ui.label(RichText::new("Imprimante").font(police_gras(13.0)));
        self.choix_imprimante(ui);
        ui.add_space(12.0);
        nombre(ui, &mut self.copies);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.copie_noir, true, "Noir et blanc");
            ui.add_space(12.0);
            ui.radio_value(&mut self.copie_noir, false, "Couleur");
        });
        ui.add_space(4.0);
        ui.add_enabled_ui(libre && self.face.is_none(), |ui| {
            faces(ui, &mut self.copie_deux);
        });
        ui.add_space(14.0);
        let choisi = self.scanners.as_ref().and_then(|l| l.get(self.scanner)).cloned();
        let deuxieme = self.face.is_some();
        if deuxieme {
            ui.label(RichText::new("Retournez la feuille sur la vitre du scanner, puis numérisez l'autre côté.").font(police_gras(13.0)));
        } else {
            ui.label(RichText::new("Placez la feuille dans le scanner, puis cliquez sur « Photocopier ».").color(GRIS));
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(libre && choisi.is_some() && !self.files.is_empty(), |ui| {
                if bouton(ui, if deuxieme { "Numériser l'autre côté" } else { "Photocopier" }, true).clicked() {
                    let f = &self.files[self.file];
                    let (s, file, sait) = (choisi.unwrap(), f.nom.clone(), f.recto_verso);
                    let (n, noir, face) = (self.copies, self.copie_noir, self.face.clone());
                    self.copie_cours = true;
                    self.copie_message = None;
                    if let Some(face) = face {
                        self.a_cote(&ctx, move || Retour::Parti(true, scan::photocopier_verso(&s, &face, &file, sait, n, noir)));
                    } else if self.copie_deux {
                        self.a_cote(&ctx, move || Retour::Face(scan::face(&s, "recto", noir)));
                    } else {
                        self.a_cote(&ctx, move || Retour::Parti(true, scan::photocopier(&s, &file, n, noir).map(Depart::Fait)));
                    }
                }
            });
            if deuxieme && libre && bouton(ui, "Annuler", false).clicked() {
                self.face = None;
            }
            if self.copie_cours {
                ui.spinner();
                ui.label("Numérisation…");
            }
        });
        if let Some((t, c)) = &self.copie_message {
            ui.add_space(6.0);
            ui.label(RichText::new(t).color(*c));
        }
    }

    // -----------------------------------------------------------------------
    //  Numérisation
    // -----------------------------------------------------------------------
    fn vue_scan(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let libre = self.scan.is_none() && !self.dialogue && !self.copie_cours;
        self.choix_scanner(ui, libre);
        ui.add_enabled(libre, egui::Checkbox::new(&mut self.nettoie, "Gris et contraste renforcé (décocher pour garder les couleurs)"));
        ui.add_space(4.0);
        let haut = ui.available_height();
        let large = ui.available_width();
        ui.horizontal_top(|ui| {
            // Aperçu
            let (r, rep) = ui.allocate_exact_size(vec2(large * 0.42, haut), Sense::click());
            let p = ui.painter();
            p.rect_filled(r, 4, BLANC);
            p.rect_stroke(r, 4, Stroke::new(1.0, BORD), StrokeKind::Inside);
            if let Some((page, t)) = &self.apercu {
                let d = r.shrink(8.0);
                let s = t.size_vec2();
                let e = (d.width() / s.x).min(d.height() / s.y);
                p.image(t.id(), Rect::from_center_size(d.center(), s * e), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), BLANC);
                if rep.on_hover_text("Cliquer pour voir en grand").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    ouvrir(page);
                }
            } else {
                p.text(r.center(), Align2::CENTER_CENTER, "Aperçu de la page", police(13.0), GRIS);
            }
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                if let Some(n) = self.question {
                    ui.label(RichText::new(format!("Pages numérisées : {n}. Y en a-t-il une autre ?")).font(police_gras(13.0)));
                    ui.label("Si oui, placez-la d'abord dans le scanner.");
                    ui.horizontal(|ui| {
                        let autre = bouton(ui, "Page suivante", false).clicked();
                        let fini = bouton(ui, "C'est tout", true).clicked();
                        if autre || fini {
                            if let Some((_, tx)) = &self.scan {
                                let _ = tx.send(autre);
                            }
                            self.question = None;
                        }
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        let choisi = self.scanners.as_ref().and_then(|l| l.get(self.scanner)).cloned();
                        ui.add_enabled_ui(libre && choisi.is_some(), |ui| {
                            if bouton(ui, "Numériser", true).clicked() {
                                let ((tx, rx), (tx2, rx2)) = (channel(), channel());
                                let c = ctx.clone();
                                scan::lancer(choisi.unwrap(), self.nettoie, tx, rx2, move || c.request_repaint());
                                self.scan = Some((rx, tx2));
                                self.journal.clear();
                                self.apercu = None;
                                self.pret = None;
                                self.enregistre = None;
                            }
                        });
                        if self.pret.is_some() {
                            ui.add_enabled_ui(!self.dialogue, |ui| {
                                if bouton(ui, "Enregistrer…", false).clicked() {
                                    self.demander_ou(&ctx);
                                }
                            });
                        }
                        if let Some(p) = &self.enregistre {
                            if bouton(ui, "Ouvrir le dossier", false).clicked() {
                                ouvrir(p.parent().unwrap_or(p));
                            }
                        }
                        if self.scan.is_some() {
                            ui.spinner();
                        }
                    });
                }
                ui.add_space(6.0);
                Frame::new().fill(BLANC).stroke(Stroke::new(1.0, BORD)).inner_margin(Margin::same(8)).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                        let t = if self.journal.is_empty() {
                            "Placez la feuille puis cliquez sur « Numériser ».\n\nLe texte est reconnu, le nom du document est proposé tout seul, et vous choisissez où l'enregistrer (PDF, ou ZIP à partir de 2 pages)."
                        } else {
                            &self.journal
                        };
                        ui.add(egui::Label::new(RichText::new(t).font(police(12.0))).selectable(true).wrap());
                    });
                });
            });
        });
    }

    // -----------------------------------------------------------------------
    //  Impression
    // -----------------------------------------------------------------------
    fn vue_impression(&mut self, ui: &mut Ui) {
        if self.suite.is_some() {
            return self.vue_tourner(ui);
        }
        let ctx = ui.ctx().clone();
        ui.label(RichText::new("Imprimante").font(police_gras(13.0)));
        self.choix_imprimante(ui);
        ui.add_space(12.0);
        ui.label(RichText::new("Document").font(police_gras(13.0)));
        ui.horizontal(|ui| {
            let l = (ui.available_width() - 130.0).max(200.0);
            ui.add(egui::TextEdit::singleline(&mut self.document).desired_width(l).margin(Margin::symmetric(8, 6)));
            ui.add_enabled_ui(!self.dialogue, |ui| {
                if bouton(ui, "Parcourir…", false).clicked() {
                    self.dialogue = true;
                    self.message = None;
                    let avant = self.document.clone();
                    self.a_cote(&ctx, move || Retour::Document(zenity(&["--title=Document à imprimer"]).ok().flatten().unwrap_or_else(|| avant.into())));
                }
            });
        });
        ui.add_space(12.0);
        nombre(ui, &mut self.exemplaires);
        ui.add_space(8.0);
        faces(ui, &mut self.recto_verso);
        if self.recto_verso {
            if let Some(f) = self.files.get(self.file) {
                let t = if f.recto_verso { "Cette imprimante imprime toute seule des deux côtés." } else { "Cette imprimante n'imprime qu'un côté : je vous dirai quand retourner le tas de feuilles." };
                ui.label(RichText::new(t).color(GRIS));
            }
        }
        ui.add_space(14.0);
        ui.add_enabled_ui(!self.imprime_cours && !self.files.is_empty() && !self.document.trim().is_empty(), |ui| {
            if bouton(ui, "Imprimer", true).clicked() {
                if Path::new(&self.document).is_file() {
                    let (f, d, n) = (self.files[self.file].nom.clone(), self.document.clone(), self.exemplaires);
                    self.imprime_cours = true;
                    self.message = None;
                    let (deux, sait) = (self.recto_verso, self.files[self.file].recto_verso);
                    self.a_cote(&ctx, move || {
                        Retour::Parti(false, if deux { rectoverso::lancer(&f, sait, Path::new(&d), n, vec![]) } else { envoyer(&f, Path::new(&d), n, &[]).map(|_| Depart::Fait(envoye(n))) })
                    });
                } else {
                    self.message = Some(("Fichier introuvable.".into(), ROUGE));
                }
            }
        });
        if let Some((t, c)) = &self.message {
            ui.add_space(6.0);
            ui.label(RichText::new(t).color(*c));
        }
    }

    // -----------------------------------------------------------------------
    //  Recto verso à la main
    // -----------------------------------------------------------------------
    fn vue_tourner(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some(s) = self.suite.clone() else { return };
        let n = s.feuilles();
        let mot = if n > 1 { "feuilles" } else { "feuille" };
        ui.label(RichText::new(if self.sorti { "C'est le moment de retourner le papier" } else { "Premier côté en cours d'impression" }).font(police_gras(17.0)));
        ui.add_space(6.0);
        if !self.sorti {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("{n} {mot} à sortir. Ne touchez à rien pour l'instant, je vous préviens dès que c'est fini."));
            });
            ui.add_space(10.0);
        } else {
            Frame::new().fill(Color32::from_rgb(0xFD, 0xF0, 0xE2)).stroke(Stroke::new(1.5, SEL)).corner_radius(4).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for t in [
                    format!("1.  Attendez que la dernière feuille soit sortie, puis prenez le tas ({n} {mot}) sans changer l'ordre."),
                    "2.  Retournez-le d'un bloc, comme on tourne la page d'un livre.".into(),
                    "3.  Retirez le papier qui reste dans le bac et mettez le tas à la place : côté blanc là où l'imprimante imprime (vers vous si le bac est à l'arrière), le haut de la page rentrant en premier.".into(),
                    "4.  Cliquez sur « Imprimer l'autre côté ».".into(),
                ] {
                    ui.add(egui::Label::new(RichText::new(t).font(police(14.0))).wrap());
                    ui.add_space(3.0);
                }
            });
            ui.add_space(10.0);
            ui.label(RichText::new("Si la dernière fois l'autre côté est mal sorti, cochez (le réglage est gardé) :").color(GRIS));
            ui.checkbox(&mut self.reglage.inverse, "Les pages n'étaient pas dans le bon ordre");
            ui.checkbox(&mut self.reglage.tourne, "L'autre côté était à l'envers (tête en bas)");
            ui.add_space(12.0);
        }
        ui.horizontal(|ui| {
            if self.sorti {
                ui.add_enabled_ui(!self.imprime_cours, |ui| {
                    if bouton(ui, "Imprimer l'autre côté", true).clicked() {
                        let r = self.reglage;
                        self.imprime_cours = true;
                        self.message = None;
                        self.a_cote(&ctx, move || Retour::Imprime(rectoverso::autre_cote(&s, r)));
                    }
                });
            } else if bouton(ui, "Tout est déjà sorti", false).clicked() {
                self.sorti = true;
            }
            ui.add_enabled_ui(!self.imprime_cours, |ui| {
                if bouton(ui, "Laisser l'autre côté blanc", false).clicked() {
                    self.suite = None;
                }
            });
        });
        if let Some((t, c)) = self.message.as_ref().filter(|(_, c)| *c == ROUGE) {
            ui.label(RichText::new(t).color(*c));
        }
    }

    // -----------------------------------------------------------------------
    //  Ajouter et supprimer
    // -----------------------------------------------------------------------
    fn vue_imprimantes(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let libre = !self.gestion_cours;
        if self.gestion_cours {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("En cours…");
            });
        } else if let Some((t, c)) = &self.gestion_message {
            ui.label(RichText::new(t).color(*c));
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.label(RichText::new("Imprimantes de cet ordinateur").font(police_gras(14.0)));
            if self.files.is_empty() {
                ui.label(RichText::new("Aucune pour l'instant.").color(GRIS));
            }
            for f in self.files.clone() {
                let auto = imprimantes::automatique(&f);
                let confirme = self.a_supprimer.as_ref() == Some(&f.nom);
                let detail = if confirme { "La supprimer ? Ses impressions en attente seront annulées." } else if auto { "Ajoutée toute seule par le système tant qu'elle est allumée." } else { &f.nom };
                ligne(ui, titre(&f), detail, |ui| {
                    if auto {
                        return;
                    }
                    ui.add_enabled_ui(libre, |ui| {
                        if confirme {
                            if bouton(ui, "Annuler", false).clicked() {
                                self.a_supprimer = None;
                            }
                            if bouton(ui, "Oui, supprimer", true).clicked() {
                                self.a_supprimer = None;
                                let (n, t) = (f.nom.clone(), titre(&f).to_string());
                                self.gerer(&ctx, move || imprimantes::supprimer(&n).map(|_| format!("{t} est supprimée.")));
                            }
                        } else if bouton(ui, "Supprimer", false).clicked() {
                            self.a_supprimer = Some(f.nom.clone());
                        }
                    });
                });
            }
            ui.add_space(12.0);
            ui.label(RichText::new("Ajouter une imprimante").font(police_gras(14.0)));
            ui.horizontal(|ui| {
                ui.add_enabled_ui(libre && !self.recherche, |ui| {
                    if bouton(ui, "Chercher les imprimantes", true).clicked() {
                        self.recherche = true;
                        self.trouvees = None;
                        self.a_cote(&ctx, || Retour::Trouvees(imprimantes::chercher()));
                    }
                });
                if self.recherche {
                    ui.spinner();
                    ui.label("Recherche sur le Wi-Fi et en USB…");
                }
            });
            if let Some(l) = self.trouvees.clone() {
                if l.is_empty() {
                    ui.label(RichText::new("Aucune nouvelle imprimante trouvée. Vérifiez qu'elle est allumée et sur le même Wi-Fi.").color(GRIS));
                }
                for t in l {
                    ligne(ui, &t.nom, t.liaison(), |ui| {
                        ui.add_enabled_ui(libre, |ui| {
                            if bouton(ui, "Ajouter", true).clicked() {
                                let t = t.clone();
                                self.gerer(&ctx, move || imprimantes::ajouter(&t).map(|_| format!("{} est ajoutée.", t.nom)));
                            }
                        });
                    });
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Ou par son adresse :");
                ui.add(egui::TextEdit::singleline(&mut self.adresse).desired_width(220.0).margin(Margin::symmetric(8, 6)).hint_text("192.168.1.20"));
                ui.add_enabled_ui(libre && !self.adresse.trim().is_empty(), |ui| {
                    if bouton(ui, "Ajouter", false).clicked() {
                        let a = self.adresse.clone();
                        self.gerer(&ctx, move || {
                            let t = imprimantes::a_l_adresse(&a)?;
                            imprimantes::ajouter(&t).map(|_| format!("{} est ajoutée.", t.nom))
                        });
                    }
                });
            });
        });
    }
}

fn faces(ui: &mut Ui, deux: &mut bool) {
    ui.horizontal(|ui| {
        ui.radio_value(deux, false, "Un seul côté");
        ui.add_space(12.0);
        ui.radio_value(deux, true, "Recto verso");
    });
}

/// Nombre d'exemplaires, au clic ou au clavier
fn nombre(ui: &mut Ui, n: &mut u32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Nombre d'exemplaires").font(police_gras(13.0)));
        ui.add_space(6.0);
        if ui.add_enabled(*n > 1, egui::Button::new(RichText::new("-").font(police_gras(15.0))).min_size(vec2(30.0, 28.0))).clicked() {
            *n -= 1;
        }
        ui.add_sized(vec2(48.0, 28.0), egui::DragValue::new(n).range(1..=99));
        if ui.add_enabled(*n < 99, egui::Button::new(RichText::new("+").font(police_gras(15.0))).min_size(vec2(30.0, 28.0))).clicked() {
            *n += 1;
        }
    });
}

fn titre(f: &File) -> &str {
    if f.info.is_empty() { &f.nom } else { &f.info }
}

/// Une imprimante sur une ligne, avec ses boutons à droite
fn ligne(ui: &mut Ui, nom: &str, detail: &str, boutons: impl FnOnce(&mut Ui)) {
    Frame::new().fill(Color32::from_rgb(0xFB, 0xFA, 0xF8)).stroke(Stroke::new(1.0, BORD)).corner_radius(4).inner_margin(Margin::symmetric(12, 7)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                boutons(ui);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.add(egui::Label::new(RichText::new(nom).font(police_gras(13.0))).truncate());
                    ui.add(egui::Label::new(RichText::new(detail).font(police(11.5)).color(GRIS)).truncate());
                });
            });
        });
    });
}

fn jauge(ui: &mut Ui, c: &Cartouche) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let p = ui.painter();
    p.with_clip_rect(Rect::from_min_size(rect.min, vec2(122.0, 30.0))).text(pos2(rect.left(), rect.center().y), Align2::LEFT_CENTER, &c.nom, police(13.0), TEXTE);
    let b = Rect::from_min_max(pos2(rect.left() + 126.0, rect.top() + 4.0), pos2(rect.right() - 250.0, rect.bottom() - 4.0));
    p.rect_filled(b, 3, FOND2);
    if c.niveau > 0 {
        let gris = [Color32::from_rgb(0x55, 0x55, 0x55)];
        let l: &[Color32] = if c.couleurs.is_empty() { &gris } else { &c.couleurs };
        // Cartouche à plusieurs encres : une bande par couleur, toutes de la même longueur
        let h = b.height() / l.len() as f32;
        for (i, coul) in l.iter().enumerate() {
            let r = Rect::from_min_size(pos2(b.left(), b.top() + i as f32 * h), vec2(b.width() * c.niveau as f32 / 100.0, h));
            p.rect_filled(r, 0, *coul);
        }
    }
    p.rect_stroke(b, 3, Stroke::new(1.0, Color32::from_rgb(0x8B, 0x6A, 0x48)), StrokeKind::Inside);
    let (t, coul) = if c.niveau < 0 {
        ("inconnu".to_string(), GRIS)
    } else if c.usagee {
        (format!("rempli à {} %{}", c.niveau, if c.a_changer() { " : à changer" } else { "" }), if c.a_changer() { ROUGE } else { TEXTE })
    } else if c.niveau == 0 {
        ("0 % : vide".into(), ROUGE)
    } else if c.a_changer() {
        (format!("{} % : bientôt vide", c.niveau), ROUGE)
    } else {
        (format!("{} %", c.niveau), TEXTE)
    };
    p.text(pos2(b.right() + 14.0, rect.center().y), Align2::LEFT_CENTER, t, police_gras(14.0), coul);
}

impl eframe::App for Appli {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        theme::capture_essai(&ctx);
        self.recevoir(&ctx);
        egui::Panel::top("bandeau").frame(Frame::new()).show(ui, |ui| self.bandeau(ui));
        egui::CentralPanel::default().frame(Frame::new().fill(FOND).inner_margin(Margin::same(14))).show(ui, |ui| match self.onglet {
            Onglet::Encre => self.vue_encre(ui),
            Onglet::Copie => self.vue_copie(ui),
            Onglet::Scan => self.vue_scan(ui),
            Onglet::Impression => self.vue_impression(ui),
            Onglet::Imprimantes => self.vue_imprimantes(ui),
        });
    }
}

/// `gestionnaire-impression --encre` : les niveaux dans le terminal
fn texte_encre() {
    for i in encre::lire() {
        match &i.source {
            Source::Direct => println!("{}", i.nom),
            Source::Ancien(d) => println!("{} (derniers chiffres connus : {d})", i.nom),
            Source::Rien(t) => println!("{} : {t}", i.nom),
        }
        for c in &i.cartouches {
            println!("  {} : {}", c.nom, if c.niveau < 0 { "inconnu".into() } else { format!("{} %", c.niveau) });
        }
    }
}

fn main() -> eframe::Result {
    if std::env::args().nth(1).as_deref() == Some("--encre") {
        texte_encre();
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(NOM).with_inner_size([820.0, 580.0]).with_min_inner_size([680.0, 440.0]).with_app_id(APP),
        ..Default::default()
    };
    eframe::run_native(NOM, options, Box::new(|cc| Ok(Box::new(Appli::nouveau(cc)))))
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn extension_remise_et_rien_d_ecrase() {
        let d = std::env::temp_dir().join(format!("gi-ranger-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let s = d.join("s.pdf");
        std::fs::write(&s, "x").unwrap();
        std::fs::write(d.join("pris.pdf"), "garde").unwrap();
        assert!(ranger(&s, &mut d.join("pris")).is_err());
        assert_eq!(std::fs::read_to_string(d.join("pris.pdf")).unwrap(), "garde");
        let mut c = d.join("M. Durand");
        ranger(&s, &mut c).unwrap();
        assert!(c.ends_with("M. Durand.pdf") && c.exists() && !s.exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
