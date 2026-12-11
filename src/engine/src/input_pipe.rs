use lightoros_plugin_base::input::PluginInputTrait;
use lightoros_plugin_base::transform::PluginTransformTrait;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;

use super::registry::*;
use super::*;

pub(crate) struct InputPipe {
    description: InputPipeDescription,
    channel: Option<Sender<InputEvent>>,
    input: Option<Plugin<dyn PluginInputTrait>>,
    transformations: Option<Vec<Plugin<dyn PluginTransformTrait>>>,
    should_stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl InputPipe {
    /// First member is the input plugin, the following ones are transformations.
    pub fn create(
        description: InputPipeDescription,
        channel: Sender<InputEvent>,
        registry: &Registry,
    ) -> Result<InputPipe, PluginError> {
        let name = &description.name;
        let Some((input_member, transform_members)) = description.members.split_first() else {
            return plugin_err!("Pipe '{}' is empty.", name);
        };

        let mut input = match registry.create_input(&input_member.kind, &input_member.config) {
            Ok(plugin) => plugin,
            Err(err) => {
                return plugin_err!(
                    "Pipe '{}': error creating input plugin '{}': {}",
                    name,
                    input_member.kind,
                    err
                );
            }
        };
        if let Err(err) = input.init() {
            return plugin_err!(
                "Pipe '{}': failed to initialize input plugin '{}': {}",
                name,
                input_member.kind,
                err
            );
        }

        let mut transformations = Vec::new();
        for member in transform_members {
            match registry.create_transform(&member.kind, &member.config) {
                Ok(plugin) => transformations.push(plugin),
                Err(err) => {
                    return plugin_err!(
                        "Pipe '{}': error creating transform plugin '{}': {}",
                        name,
                        member.kind,
                        err
                    );
                }
            }
        }

        Ok(InputPipe {
            description,
            channel: Some(channel),
            input: Some(input),
            transformations: Some(transformations),
            should_stop: Arc::new(AtomicBool::new(false)),
            handle: None,
        })
    }

    pub fn start(&mut self) -> Result<(), PluginError> {
        if self.handle.is_some() {
            return plugin_err!(
                "Cannot start input pipe '{}', because it's already running.",
                self.description.name
            );
        }

        let name = self.description.name.clone();
        let priority = self.description.priority;
        let should_stop = self.should_stop.clone();
        let channel = self.channel.take().unwrap(); // TODO error handling
        let mut input = self.input.take().unwrap(); // TODO error handling
        let transformations = self.transformations.take().unwrap(); // TODO error handling

        should_stop.store(false, Ordering::SeqCst);

        // run pipe in a thread
        let handle = std::thread::Builder::new()
            .name(name.clone())
            .spawn(move || {
                while !should_stop.load(Ordering::SeqCst) {
                    // get data from input
                    let mut data_in = match input.get() {
                        Ok(Some(data)) => data,
                        Ok(None) => continue,
                        Err(err) => {
                            eprintln!("[{}] Failed getting data from '{}'. sleeping", name, err);
                            std::thread::sleep(Duration::from_millis(5000));
                            continue;
                        }
                    };
                    // transform data if necessary
                    for transformator in &transformations {
                        data_in = match transformator.transform(&data_in) {
                            Ok(data) => data,
                            Err(err) => {
                                eprintln!(
                                    "[{}] Failed transforming data in '{}': {}. sleeping",
                                    name, transformator, err
                                );
                                std::thread::sleep(Duration::from_millis(5000));
                                continue;
                            }
                        };
                    }
                    // send data to the engine thread
                    let event = InputEvent::create(Arc::new(data_in), priority);
                    if channel.send(event).is_err() {
                        // should only happen when the main engine stopped
                        eprintln!("[{}] Failed sending data to engine.", name);
                        break;
                    }
                }
            })
            .unwrap();

        self.handle = Some(handle);

        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), PluginError> {
        if self.handle.is_none() {
            return plugin_err!(
                "Cannot stop input pipe '{}', because it's not running.",
                self.description.name
            );
        }

        self.should_stop.store(true, Ordering::SeqCst);

        self.handle
            .take()
            .expect("Called stop on non-running thread")
            .join()
            .expect("Could not join spawned thread");

        self.handle = None;

        Ok(())
    }
}

impl std::fmt::Display for InputPipe {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let name = &self.description.name;
        match &self.handle {
            Some(handle) => {
                write!(
                    f,
                    "[ Name: {}, State: running, ID: {:?} ]",
                    name,
                    handle.thread().id(),
                )
            }
            None => {
                write!(f, "[ Name: {}, State: stopped ]", name)
            }
        }
    }
}
