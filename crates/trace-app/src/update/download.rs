//! Asks GitHub and downloads. Everything here waits for the network.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};

use super::{Installation, Offer, Package, compare};
use crate::language::{problem, tr};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// For the short answer about the newest release.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
/// A download ends if nothing at all arrives for this time.
const SILENCE: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 60 });
const MAX_ANSWER: u64 = 1024 * 1024;
const BLOCK: usize = 64 * 1024;

/// How far a download is. Shared with the thread that downloads.
#[derive(Debug, Default)]
pub(crate) struct Progress {
    done: AtomicU64,
    cancelled: AtomicBool,
}

impl Progress {
    /// Between 0 and 1.
    pub(crate) fn part(&self, offer: &Offer) -> f32 {
        self.done.load(Ordering::Relaxed) as f32 / offer.size.max(1) as f32
    }

    pub(super) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub(super) fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// `url` is the address that was compiled in. If that is encrypted, everything has to be.
fn agent(url: &str) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(url.starts_with("https://"))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(ANSWER_TIMEOUT))
        .timeout_per_read(Some(SILENCE))
        // GitHub wants to know a name.
        .user_agent("Timesaver")
        .build()
        .into()
}

impl Installation {
    /// Looks for a newer build.
    pub(crate) fn check(&self) -> Result<Option<Offer>, String> {
        let current = self.build.ok_or(tr!(
            "this copy was built by hand and has no build number",
            "diese Kopie wurde von Hand gebaut und hat keine Build-Nummer"
        ))?;
        let kind = self.kind.ok_or(tr!(
            "this copy cannot update itself; only installed .deb and .rpm packages can",
            "diese Kopie kann sich nicht selbst aktualisieren; das können nur installierte \
                 .deb- und .rpm-Pakete"
        ))?;
        let json = self.ask().map_err(|error| problem(&error))?;
        compare(&json, current, kind)
    }

    fn ask(&self) -> Result<String> {
        let answer = agent(&self.newest)
            .get(&self.newest)
            .config()
            .timeout_global(Some(ANSWER_TIMEOUT))
            .build()
            .header("Accept", "application/vnd.github+json")
            .call();
        let mut answer = match answer {
            Ok(answer) => answer,
            Err(ureq::Error::StatusCode(404)) => bail!(tr!(
                "nothing has been published yet",
                "es wurde noch nichts veröffentlicht"
            )),
            Err(ureq::Error::StatusCode(403 | 429)) => {
                bail!(tr!(
                    "GitHub was asked too often from this network; try again in an hour",
                    "GitHub wurde aus diesem Netz zu oft gefragt; versuche es in einer Stunde noch \
                     einmal"
                ))
            }
            Err(error) => {
                return Err(error).context(tr!(
                    "GitHub could not be reached",
                    "GitHub war nicht erreichbar"
                ));
            }
        };
        let body = answer.body_mut().with_config().limit(MAX_ANSWER);
        body.read_to_string().context(tr!(
            "the answer of GitHub could not be read",
            "die Antwort von GitHub war nicht lesbar"
        ))
    }

    /// Downloads and checks the file of an offer. Calls `wake` when there is progress to show.
    pub(crate) fn download(
        &self,
        offer: &Offer,
        progress: &Progress,
        wake: &dyn Fn(),
    ) -> Result<Package> {
        let folder = self.private_work_folder()?;
        let folder = folder.join(format!("build-{}", offer.build));
        fs::create_dir_all(&folder).context(tr!(
            "the download could not be saved",
            "das Geladene ließ sich nicht speichern"
        ))?;
        // Another window may download too, and a cancelled download may still wait for the network.
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let part = folder.join(format!("{}-{number}.part", std::process::id()));
        let result = fetch(&self.newest, offer, &part, progress, wake);
        let file = folder.join(offer.kind.file_name());
        let result = result.and_then(|()| {
            fs::rename(&part, &file).context(tr!(
                "the download could not be saved",
                "das Geladene ließ sich nicht speichern"
            ))
        });
        if let Err(error) = result {
            // It may not exist.
            let _ = fs::remove_file(&part);
            return Err(error);
        }
        Ok(Package {
            kind: offer.kind,
            file,
        })
    }
}

fn fetch(
    newest: &str,
    offer: &Offer,
    path: &Path,
    progress: &Progress,
    wake: &dyn Fn(),
) -> Result<()> {
    let broken = || tr!("the download broke off", "das Laden brach ab");
    let unsaved = || {
        tr!(
            "the download could not be saved; is the disk full?",
            "das Geladene ließ sich nicht speichern; ist der Datenträger voll?",
        )
    };
    let answer = agent(newest).get(&offer.url).call().with_context(broken)?;
    // One byte more shows that the file is too long.
    let mut input = answer
        .into_body()
        .into_reader()
        .take(offer.size.saturating_add(1));
    let mut file = File::create(path).with_context(unsaved)?;
    let mut hash = Sha256::new();
    let mut block = vec![0; BLOCK];
    let (mut done, mut shown) = (0, 0);
    loop {
        ensure!(
            !progress.cancelled(),
            tr!("it was cancelled", "es wurde abgebrochen")
        );
        let count = input.read(&mut block).with_context(broken)?;
        if count == 0 {
            break;
        }
        hash.update(&block[..count]);
        file.write_all(&block[..count]).with_context(unsaved)?;
        done += count as u64;
        progress.done.store(done, Ordering::Relaxed);
        if (done - shown) * 100 > offer.size {
            shown = done;
            wake();
        }
    }
    file.sync_all().with_context(unsaved)?;
    let found: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    ensure!(
        done == offer.size && found == offer.sha256,
        tr!(
            "the downloaded file is damaged (its checksum is wrong)",
            "die geladene Datei ist beschädigt (ihre Prüfsumme stimmt nicht)"
        )
    );
    Ok(())
}
