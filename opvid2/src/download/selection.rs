//! Selection and final validation shared by desktop and headless clients.
use super::*;

#[derive(Default)]
pub struct Selection {
    pub info: Option<Arc<Catalog>>,
    pub stale: bool,
    picks: Option<quality::Picks>,
    remembered: std::collections::HashMap<&'static str, (Vec<Stream>, &'static str)>,
    pub kind: &'static str,
    pub video: Option<Stream>,
    pub audio: Vec<Stream>,
    pub sub: Option<Caption>,
    pub ext: &'static str,
}
impl Selection {
    /// Explicit format IDs remain addressable by automation clients.
    pub fn new(catalog: Arc<Catalog>) -> Self {
        Self::build(catalog, None)
    }
    pub fn recommended(catalog: Arc<Catalog>) -> Self {
        let picks = quality::Picks::new(&catalog);
        Self::build(catalog, Some(picks))
    }
    fn build(catalog: Arc<Catalog>, picks: Option<quality::Picks>) -> Self {
        let video = catalog
            .video
            .iter()
            .find(|s| !catalog.audio.is_empty() || s.audio)
            .or_else(|| catalog.video.first())
            .cloned();
        let kind = catalog.outputs().into_iter().next();
        let mut sel = Self {
            video: if picks.is_some() { None } else { video },
            picks,
            sub: catalog.subs.first().cloned(),
            info: Some(catalog),
            ..Default::default()
        };
        if let Some(kind) = kind {
            sel.change_kind(kind);
        }
        sel
    }
    pub fn videos(&self) -> &[Stream] {
        if let Some(p) = &self.picks {
            p.videos(self.kind == OUTPUTS[0])
        } else {
            self.info.as_ref().map_or(&[], |c| c.video.as_slice())
        }
    }
    pub fn choices(&self) -> Vec<Stream> {
        let Some(c) = &self.info else { return vec![] };
        let v = if self.kind == OUTPUTS[0] {
            self.video.as_ref()
        } else {
            None
        };
        if let Some(p) = &self.picks {
            p.tracks(v)
        } else {
            c.tracks(v)
        }
    }
    pub fn choose(&mut self, mode: &str) -> Result<()> {
        let mode = self
            .info
            .as_ref()
            .ok_or(STALE)?
            .outputs()
            .into_iter()
            .find(|k| *k == mode)
            .ok_or(STALE)?;
        self.change_kind(mode);
        Ok(())
    }
    fn change_kind(&mut self, mode: &'static str) {
        if mode == self.kind {
            return;
        }
        if !self.kind.is_empty() {
            self.remembered
                .insert(self.kind, (std::mem::take(&mut self.audio), self.ext));
        }
        self.kind = mode;
        if self.picks.is_some() && OUTPUTS[..2].contains(&mode) {
            let options = self.videos();
            self.video = self
                .video
                .as_ref()
                .and_then(|old| {
                    options
                        .iter()
                        .find(|s| s.metrics.resolution == old.metrics.resolution)
                })
                .or_else(|| options.first())
                .cloned();
        }
        if let Some((tracks, ext)) = self.remembered.remove(mode) {
            let choices = self.choices();
            self.audio = tracks
                .into_iter()
                .filter_map(|a| {
                    if choices.contains(&a) {
                        Some(a)
                    } else if a.video && self.picks.is_some() {
                        choices.iter().find(|s| s.lang == a.lang).cloned()
                    } else {
                        None
                    }
                })
                .collect();
            self.ext = ext;
            return;
        }
        self.ext = if mode == OUTPUTS[3] { "srt" } else { "mp3" };
        self.audio.clear();
        if mode == OUTPUTS[0] || mode == OUTPUTS[2] {
            let options = self.choices();
            if let Some(a) = options
                .iter()
                .find(|v| v.lang == "ru" || v.lang == "rus")
                .or_else(|| options.first())
            {
                self.audio.push(a.clone())
            }
        }
    }

    /// Returns true when changing quality invalidated a selected embedded track.
    pub fn select_video(&mut self, v: Stream) -> Result<bool> {
        if !(self.kind == OUTPUTS[0] || self.kind == OUTPUTS[1]) || !self.videos().contains(&v) {
            return Err(STALE);
        }
        let changed = self.audio.iter().any(|a| a.video && a.id != v.id);
        self.video = Some(v);
        if changed && self.picks.is_some() {
            let choices = self.choices();
            let before = self.audio.len();
            self.audio.retain_mut(|track| {
                if choices.contains(track) {
                    return true;
                }
                if let Some(a) = choices.iter().find(|s| s.lang == track.lang) {
                    *track = a.clone();
                    return true;
                }
                false
            });
            return Ok(self.audio.len() < before);
        }
        if changed {
            self.audio.retain(|a| !a.video);
        }
        Ok(changed)
    }
    pub fn toggle_track(&mut self, a: Stream) -> Result<()> {
        if !(self.kind == OUTPUTS[0] || self.kind == OUTPUTS[2]) || !self.choices().contains(&a) {
            return Err(STALE);
        }
        if self.kind == OUTPUTS[2] {
            self.audio = vec![a]
        } else if self.audio.contains(&a) {
            self.audio.retain(|s| s != &a)
        } else {
            self.audio.push(a)
        }
        Ok(())
    }
    pub fn select_caption(&mut self, sub: Caption) -> Result<()> {
        if self.kind != OUTPUTS[3] || !self.info.as_ref().is_some_and(|c| c.subs.contains(&sub)) {
            return Err(STALE);
        }
        self.sub = Some(sub);
        Ok(())
    }
    pub fn set_extension(&mut self, ext: &str) -> Result<()> {
        let allowed: &[&'static str] = if self.kind == OUTPUTS[2] {
            &AUDIO
        } else if self.kind == OUTPUTS[3] {
            &["srt", "vtt"]
        } else {
            return Err(STALE);
        };
        self.ext = allowed.iter().copied().find(|e| *e == ext).ok_or(STALE)?;
        Ok(())
    }
    pub fn request(&self) -> Option<Arc<Request>> {
        self.request_with(self.picks.is_some(), self.picks.is_some())
    }
    pub(crate) fn request_with(&self, editing: bool, prefer_aac: bool) -> Option<Arc<Request>> {
        if self.stale {
            return None;
        }
        let catalog = self.info.clone()?;
        let kind = self.kind;
        let mut req = Request {
            catalog,
            kind,
            video: None,
            audio: vec![],
            sub: None,
            editing_mp4: editing && kind == OUTPUTS[0],
            ext: "",
        };
        if !req.catalog.outputs().contains(&kind) {
            return None;
        }
        if kind == OUTPUTS[0] || kind == OUTPUTS[2] {
            let choices = self.choices();
            if self.audio.is_empty()
                || self
                    .audio
                    .iter()
                    .enumerate()
                    .any(|(i, a)| !choices.contains(a) || self.audio[..i].contains(a))
            {
                return None;
            }
            req.audio = if prefer_aac && kind == OUTPUTS[0] {
                self.audio
                    .iter()
                    .map(|track| track.editing_audio(&req.catalog).clone())
                    .collect()
            } else {
                self.audio.clone()
            };
        }
        if kind == OUTPUTS[0] || kind == OUTPUTS[1] {
            let v = self.video.as_ref()?;
            if !self.videos().contains(v) || !req.catalog.video.contains(v) {
                return None;
            }
            req.video = Some(v.clone());
            req.ext = if req.editing_mp4
                || v.ext == "mp4"
                    && req
                        .audio
                        .iter()
                        .all(|a| matches!(a.ext.as_str(), "m4a" | "mp4"))
            {
                "mp4"
            } else {
                "mkv"
            };
        } else if kind == OUTPUTS[2] && AUDIO.contains(&self.ext) && req.audio.len() == 1 {
            req.ext = self.ext
        } else if kind == OUTPUTS[3] && matches!(self.ext, "vtt" | "srt") {
            let sub = self.sub.as_ref()?;
            if !req.catalog.subs.contains(sub) {
                return None;
            }
            req.sub = Some(sub.clone());
            req.ext = self.ext
        } else if kind == OUTPUTS[4] {
            req.ext = "jpg"
        } else {
            return None;
        }
        Some(Arc::new(req))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_selection_preserves_order_and_checks_each_mode() {
        let catalog = Catalog::fixture(
            br#"{
            "id":"clip","title":"clip.part.01","formats":[
                {"format_id":"ru","language":"ru","vcodec":"none","ext":"m4a"},
                {"format_id":"en","language":"en","vcodec":"none","ext":"opus"},
                {"format_id":"v","height":720,"acodec":"none","ext":"mp4"}
            ],"subtitles":{"ru":[{"ext":"vtt"}]}
        }"#,
        );
        let mut sel = Selection::new(catalog.clone());
        let first = sel.request().unwrap();
        assert_eq!(first.name(), "clip.part.01.mp4");
        assert_eq!(first.audio()[0].id(), "ru");
        assert!(sel.choose(OUTPUTS[4]).is_err());
        assert!(sel.toggle_track(catalog.video[0].clone()).is_err());
        sel.toggle_track(catalog.audio[0].clone()).unwrap();
        sel.choose(OUTPUTS[2]).unwrap();
        sel.set_extension("wav").unwrap();
        assert_eq!(sel.request().unwrap().extension(), "wav");
        sel.choose(OUTPUTS[3]).unwrap();
        assert!(sel.set_extension("mp3").is_err());
        sel.set_extension("vtt").unwrap();
        assert_eq!(sel.request().unwrap().name(), "clip.part.01.ru.vtt");
        sel.choose(OUTPUTS[0]).unwrap();
        let req = sel.request().unwrap();
        assert_eq!(req.extension(), "mkv");
        assert_eq!(
            req.audio().iter().map(Stream::id).collect::<Vec<_>>(),
            ["ru", "en"]
        );
        sel.audio.push(catalog.audio[0].clone());
        assert!(sel.request().is_none());
        sel.audio.pop();
        sel.stale = true;
        assert!(sel.request().is_none());
        assert_eq!(first.audio().len(), 1);
    }

    #[test]
    fn embedded_tracks_follow_video_and_private_urls_are_redacted() {
        let link = Link::parse("https://example.org/clip?signature=private").unwrap();
        assert!(!format!("{link:?}").contains("private"));
        let catalog = Arc::new(
            Catalog::parse(
                link,
                Access::default(),
                br#"{
            "id":"clip","title":"private","formats":[
                {"format_id":"lo","ext":"mp4"},
                {"format_id":"hi","ext":"mp4"}
            ]
        }"#,
            )
            .unwrap(),
        );
        let mut sel = Selection::new(catalog.clone());
        assert!(!format!("{:?}", sel.request().unwrap()).contains("private"));
        assert!(sel.select_video(catalog.video[1].clone()).unwrap());
        assert!(sel.request().is_none());
        assert!(sel.toggle_track(catalog.video[0].clone()).is_err());
        sel.toggle_track(catalog.video[1].clone()).unwrap();
        let req = sel.request().unwrap();
        assert_eq!(req.video(), req.audio().first());
    }
}
