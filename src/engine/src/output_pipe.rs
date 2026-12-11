use lightoros_plugin_base::output::PluginOutputTrait;
use lightoros_plugin_base::transform::PluginTransformTrait;
use std::thread::JoinHandle;

use super::registry::*;
use super::*;

pub(crate) struct OutputPipe {
    description: OutputPipeDescription,
    channel: Option<Receiver<Arc<Frame>>>,
    output: Option<Plugin<dyn PluginOutputTrait>>,
    transformations: Option<Vec<Plugin<dyn PluginTransformTrait>>>,
    handle: Option<JoinHandle<()>>,
}

impl OutputPipe {
    /// Last member is the output plugin, the ones before are transformations.
    pub fn create(
        description: OutputPipeDescription,
        channel: Receiver<Arc<Frame>>,
        registry: &Registry,
    ) -> Result<OutputPipe, PluginError> {
        let name = &description.name;
        let Some((output_member, transform_members)) = description.members.split_last() else {
            return plugin_err!("Pipe '{}' is empty.", name);
        };

        let mut output = match registry.create_output(&output_member.kind, &output_member.config) {
            Ok(plugin) => plugin,
            Err(err) => {
                return plugin_err!(
                    "Pipe '{}': error creating output plugin '{}': {}",
                    name,
                    output_member.kind,
                    err
                );
            }
        };
        if let Err(err) = output.init() {
            return plugin_err!(
                "Pipe '{}': failed to initialize output plugin '{}': {}",
                name,
                output_member.kind,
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

        Ok(OutputPipe {
            description,
            channel: Some(channel),
            output: Some(output),
            transformations: Some(transformations),
            handle: None,
        })
    }

    pub fn start(&mut self) -> Result<(), PluginError> {
        if self.handle.is_some() {
            return plugin_err!(
                "Cannot start output pipe '{}', because it's already running.",
                self.description.name
            );
        }

        let channel = self.channel.take().unwrap(); // TODO error handling
        let mut output = self.output.take().unwrap(); // TODO error handling
        let transformations = self.transformations.take().unwrap(); // TODO error handling
        let pipe_name = self.description.name.clone();

        let handle = std::thread::Builder::new()
            .name(pipe_name.clone())
            .spawn(move || {
                loop {
                    // wait for incoming data from engine thread
                    let data_in: Arc<Frame> = match channel.recv() {
                        Ok(data) => data,
                        Err(error) => {
                            eprintln!("[{}] Error receiving data: {}", pipe_name, error);
                            std::thread::sleep(Duration::from_millis(5000));
                            continue;
                        }
                    };
                    let mut data_ref: &Frame = &data_in;

                    if data_ref.rgb().is_empty() {
                        // stop command from the engine
                        break;
                    }

                    let mut data_out: Frame;
                    // transform data if necessary
                    for transformator in &transformations {
                        data_out = match transformator.transform(data_ref) {
                            Ok(data) => data,
                            Err(err) => {
                                eprintln!(
                                    "[{}] Failed transforming data in '{}': {}. sleeping",
                                    pipe_name, transformator, err
                                );
                                std::thread::sleep(Duration::from_millis(5000));
                                continue;
                            }
                        };
                        data_ref = &data_out;
                    }
                    let result = output.send(data_ref);
                    if result.is_err() {
                        eprintln!(
                            "[{}] Failes sending data to '{}': {}. sleeping",
                            pipe_name,
                            output,
                            result.err().unwrap()
                        );
                        std::thread::sleep(Duration::from_millis(5000));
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
                "Cannot stop output pipe '{}', because it's not running.",
                self.description.name
            );
        }

        self.handle
            .take()
            .expect("Called stop on non-running thread")
            .join()
            .expect("Could not join spawned thread");

        self.handle = None;

        Ok(())
    }
}

impl std::fmt::Display for OutputPipe {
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
