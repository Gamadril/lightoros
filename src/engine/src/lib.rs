use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lightoros_plugin_base::*;

use data_types::*;
use input_pipe::InputPipe;
use output_pipe::OutputPipe;
use registry::Registry;

mod data_types;
mod input_pipe;
mod output_pipe;
mod registry;

/// Pause of a pipe after a plugin error.
const ERROR_BACKOFF: Duration = Duration::from_secs(5);

/// Runs input pipes, picks the input with the highest priority and feeds its frames to all output pipes.
pub struct LightorosEngine {
    stop: Arc<AtomicBool>,
    /// joined in this order on stop: input pipes, engine thread, output pipes
    threads: Vec<JoinHandle<()>>,
}

impl Default for LightorosEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LightorosEngine {
    pub fn new() -> LightorosEngine {
        LightorosEngine {
            stop: Arc::new(AtomicBool::new(false)),
            threads: Vec::new(),
        }
    }

    pub fn start(&mut self, config_str: String, plugins_path: String) -> PluginResult<()> {
        if !self.threads.is_empty() {
            return plugin_err!("Cannot start engine, because it's already running.");
        }

        let config: Config = match serde_json::from_str(&config_str) {
            Ok(config) => config,
            Err(error) => return plugin_err!("Invalid configuration: {}", error),
        };
        let registry = Registry::scan(&plugins_path)?;

        // create all pipes before starting any thread, so a broken config starts nothing
        let inputs = config
            .input
            .into_iter()
            .map(|description| InputPipe::create(description, &registry))
            .collect::<PluginResult<Vec<_>>>()?;
        let mut output_senders = Vec::new();
        let mut outputs = Vec::new();
        for description in config.output {
            // one frame in flight per output: a slow output drops frames instead of queueing them
            let (sender, receiver) = mpsc::sync_channel(1);
            output_senders.push(sender);
            outputs.push(OutputPipe::create(description, receiver, &registry)?);
        }

        self.stop.store(false, Ordering::SeqCst);
        let inactivity = Duration::from_millis(config.max_input_inactivity_period);
        let result = self.spawn_all(inputs, outputs, output_senders, inactivity);
        if result.is_err() {
            self.stop_threads();
        } else {
            println!("Main engine started");
        }
        result
    }

    fn spawn_all(
        &mut self,
        inputs: Vec<InputPipe>,
        outputs: Vec<OutputPipe>,
        output_senders: Vec<SyncSender<Arc<Frame>>>,
        inactivity: Duration,
    ) -> PluginResult<()> {
        let (input_sender, input_receiver) = mpsc::channel();
        for pipe in inputs {
            self.threads
                .push(pipe.spawn(input_sender.clone(), self.stop.clone())?);
        }
        drop(input_sender);

        let stop = self.stop.clone();
        self.threads.push(spawn("engine", move || {
            run_engine(&stop, input_receiver, output_senders, inactivity)
        })?);

        for pipe in outputs {
            self.threads.push(pipe.spawn()?);
        }
        Ok(())
    }

    pub fn stop(&mut self) -> PluginResult<()> {
        if self.threads.is_empty() {
            return plugin_err!("Cannot stop engine, because it's not running.");
        }
        println!("Stopping lightoros engine...");
        self.stop_threads();
        println!("Main engine stopped");
        Ok(())
    }

    fn stop_threads(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for handle in self.threads.drain(..) {
            let name = handle.thread().name().unwrap_or("unnamed").to_string();
            if handle.join().is_err() {
                eprintln!("Thread '{}' panicked", name);
            }
        }
    }
}

impl Drop for LightorosEngine {
    fn drop(&mut self) {
        self.stop_threads();
    }
}

/// Forwards frames of the input with the highest priority. A lower priority input takes over
/// when the current one sent nothing for `inactivity`.
fn run_engine(
    stop: &AtomicBool,
    input_receiver: Receiver<InputEvent>,
    output_senders: Vec<SyncSender<Arc<Frame>>>,
    inactivity: Duration,
) {
    let mut current_priority = 0;
    let mut last_event = Instant::now();

    // output pipes end when this returns and the senders are dropped
    while !stop.load(Ordering::SeqCst) {
        // timeout bounds the reaction time to stop requests
        let event = match input_receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(event) => event,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return, // all input pipes ended
        };

        if event.priority >= current_priority || last_event.elapsed() >= inactivity {
            current_priority = event.priority;
            last_event = Instant::now();
        } else {
            continue;
        }

        for sender in &output_senders {
            // Full: output still busy with the previous frame, drop this one.
            // Disconnected: output pipe thread ended, it logged why.
            let _ = sender.try_send(Arc::clone(&event.data));
        }
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> PluginResult<JoinHandle<()>> {
    match std::thread::Builder::new().name(name.to_string()).spawn(f) {
        Ok(handle) => Ok(handle),
        Err(err) => plugin_err!("Cannot start thread '{}': {}", name, err),
    }
}

/// Sleeps for `duration` or until a stop is requested.
fn sleep_unless_stopped(stop: &AtomicBool, duration: Duration) {
    let end = Instant::now() + duration;
    while !stop.load(Ordering::SeqCst) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
}
