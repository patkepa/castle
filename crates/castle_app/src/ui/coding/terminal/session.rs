//! A local PTY owned by a window. No agent connection, journal or command log.
use std::sync::{Arc, Mutex, OnceLock};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    sync::FairMutex,
    term::{Config, Osc52, TermMode},
    tty,
};
use castle_runtime::coding::Workspace;

use super::display::palette;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Size {
    pub cols: u16,
    pub rows: u16,
    pub width: u16,
    pub height: u16,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.rows.into()
    }

    fn columns(&self) -> usize {
        self.cols.into()
    }
}

impl Size {
    fn window(self) -> WindowSize {
        WindowSize {
            num_cols: self.cols,
            num_lines: self.rows,
            cell_width: self.width,
            cell_height: self.height,
        }
    }
}

#[derive(Clone)]
pub(super) struct Listener {
    wake: async_channel::Sender<()>,
    writer: Arc<OnceLock<EventLoopSender>>,
    size: Arc<Mutex<Size>>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        // Reply on the I/O thread, even while the panel is hidden. Only
        // repaint notifications can be coalesced. Never wait for the UI.
        let reply = match event {
            Event::Wakeup => {
                let _ = self.wake.try_send(());
                return;
            }
            Event::Exit => {
                self.wake.close();
                return;
            }
            Event::PtyWrite(text) => text,
            Event::TextAreaSizeRequest(format) => format(self.size.lock().unwrap().window()),
            Event::ColorRequest(index, format) => format(palette(index)),
            _ => return,
        };
        if let Some(writer) = self.writer.get() {
            let _ = writer.send(Msg::Input(reply.into_bytes().into()));
        }
    }
}

pub(super) struct Session {
    pub grid: Arc<FairMutex<Term<Listener>>>,
    writer: EventLoopSender,
    size: Arc<Mutex<Size>>,
}

impl Session {
    pub fn start(
        folder: &Workspace,
        shell: Option<tty::Shell>,
    ) -> anyhow::Result<(Self, async_channel::Receiver<()>)> {
        folder.verify()?;
        let options = tty::Options {
            shell,
            working_directory: Some(folder.path().to_owned()),
            env: [
                ("TERM".into(), "xterm-256color".into()),
                ("COLORTERM".into(), "truecolor".into()),
                ("TERM_PROGRAM".into(), "Castle".into()),
                ("PWD".into(), folder.path().to_string_lossy().into_owned()),
            ]
            .into(),
            ..Default::default()
        };
        let initial = Size {
            cols: 80,
            rows: 24,
            width: 8,
            height: 18,
        };
        let pty = tty::new(&options, initial.window(), 0)?;
        let (wake, updates) = async_channel::bounded(1);
        let size = Arc::new(Mutex::new(initial));
        let listener = Listener {
            wake,
            writer: Arc::default(),
            size: size.clone(),
        };
        let config = Config {
            osc52: Osc52::Disabled,
            ..Default::default()
        };
        let grid = Arc::new(FairMutex::new(Term::new(
            config,
            &initial,
            listener.clone(),
        )));
        let event_loop = EventLoop::new(grid.clone(), listener.clone(), pty, true, false)?;
        let writer = listener.writer.get_or_init(|| event_loop.channel()).clone();
        event_loop.spawn();
        Ok((Self { grid, writer, size }, updates))
    }

    pub fn resize(&self, size: Size) {
        if *self.size.lock().unwrap() == size {
            return;
        }
        // The parser can request the size while it holds the grid lock.
        let mut term = self.grid.lock();
        *self.size.lock().unwrap() = size;
        term.resize(size);
        let _ = self.writer.send(Msg::Resize(size.window()));
    }

    pub fn mode(&self) -> TermMode {
        *self.grid.lock().mode()
    }

    pub fn write(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let mut term = self.grid.lock();
        term.selection = None;
        term.scroll_display(Scroll::Bottom);
        let _ = self.writer.send(Msg::Input(bytes.into()));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // The event loop drops the PTY and waits for its child off the UI thread.
        let _ = self.writer.send(Msg::Shutdown);
    }
}
