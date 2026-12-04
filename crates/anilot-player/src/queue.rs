//! `MpvCommandQueue`: один поток, который последовательно выполняет команды плеера.
//! Блокирующие вызовы libmpv (`loadfile`, точная перемотка по сети) никогда не выполняются в потоке интерфейса.

use std::sync::mpsc::{channel, Sender};
use std::thread::JoinHandle;

pub struct CommandQueue<C: Send + 'static> {
    pub tx: Sender<C>,
    pub handle: JoinHandle<()>,
}

impl<C: Send + 'static> CommandQueue<C> {
    /// `handler` возвращает `false`, чтобы остановить поток (команда Shutdown).
    pub fn spawn(
        name: &str,
        mut handler: impl FnMut(C) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        let (tx, rx) = channel::<C>();
        let handle = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                while let Ok(cmd) = rx.recv() {
                    if !handler(cmd) {
                        break;
                    }
                }
            })?;
        Ok(Self { tx, handle })
    }
}
