//! Now-playing info from the Windows media session (SMTC).
//! Works with anything that publishes a media session: Spotify, browsers, VLC, foobar2000…

use std::future::{Future, IntoFuture};
use std::pin::pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
use std::time::Duration;

use windows::core::Interface;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::IBufferByteAccess;

#[derive(Clone, Default)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub pos: f64,
    pub len: f64,
    pub art: Option<Vec<u8>>,
}

impl Track {
    pub fn key(&self) -> String {
        format!("{}\u{1f}{}\u{1f}{}", self.title, self.artist, self.album)
    }
    pub fn has_meta(&self) -> bool {
        !self.title.trim().is_empty() || !self.artist.trim().is_empty()
    }
}

/// WinRT calls need an initialized COM apartment; the daemon has none.
pub fn com_init() {
    use std::sync::Once;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    });
}

/// Minimal blocking executor for WinRT IAsyncOperation (no extra crates).
pub fn block_on<F: Future>(fut: F) -> F::Output {
    fn noop(_: *const ()) {}
    fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(fut);
    loop {
        if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn read_stream(
    stream: windows::Storage::Streams::IRandomAccessStreamWithContentType,
) -> Option<Vec<u8>> {
    let size = stream.Size().ok()? as u32;
    if size == 0 || size > 32 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    block_on(reader.LoadAsync(size).ok()?.into_future()).ok()?;
    let buf = reader.ReadBuffer(size).ok()?;
    let len = buf.Length().ok()? as usize;
    if len == 0 {
        return None;
    }
    let access: IBufferByteAccess = buf.cast().ok()?;
    let ptr = unsafe { access.Buffer().ok()? };
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
    Some(bytes)
}

/// Ask Windows for the current media session. Returns None when nothing is playing.
pub fn fetch() -> Option<Track> {
    com_init();
    let mgr = block_on(
        GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .ok()?
            .into_future(),
    )
    .ok()?;

    let sessions = mgr.GetSessions().ok()?;
    let n = sessions.Size().ok()?;
    if n == 0 {
        return None;
    }

    let mut pick: Option<windows::Media::Control::GlobalSystemMediaTransportControlsSession> = None;
    let mut fallback = None;
    for i in 0..n {
        let Ok(s) = sessions.GetAt(i) else { continue };
        let st = s
            .GetPlaybackInfo()
            .and_then(|p| p.PlaybackStatus())
            .unwrap_or(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed);
        if fallback.is_none() {
            fallback = Some((s.clone(), st));
        }
        if st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing {
            pick = Some(s);
            break;
        }
    }
    let (session, status) = match pick {
        Some(s) => {
            let st = s
                .GetPlaybackInfo()
                .and_then(|p| p.PlaybackStatus())
                .unwrap_or(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
            (s, st)
        }
        None => fallback?,
    };
    if status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed {
        return None;
    }

    let props = block_on(session.TryGetMediaPropertiesAsync().ok()?.into_future()).ok()?;
    let title = props.Title().map(|h| h.to_string()).unwrap_or_default();
    let artist = props.Artist().map(|h| h.to_string()).unwrap_or_default();
    let album = props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default();

    let mut pos = 0.0;
    let mut len = 0.0;
    if let Ok(tl) = session.GetTimelineProperties() {
        pos = tl.Position().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
        len = tl.EndTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
    }

    let art = props
        .Thumbnail()
        .ok()
        .and_then(|r| block_on(r.OpenReadAsync().ok()?.into_future()).ok())
        .and_then(read_stream);

    Some(Track {
        title,
        artist,
        album,
        playing: status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing,
        pos,
        len,
        art,
    })
}
