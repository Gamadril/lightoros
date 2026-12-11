use std::sync::mpsc::Sender;

use lightoros_plugin_base::input::PluginInputTrait;
use lightoros_plugin_base::transform::PluginTransformTrait;

use super::registry::*;
use super::*;

/// Input plugin followed by transformations, runs in its own thread and sends frames to the engine.
pub(crate) struct InputPipe {
    name: String,
    priority: u8,
    input: Plugin<dyn PluginInputTrait>,
    transformations: Vec<Plugin<dyn PluginTransformTrait>>,
}

impl InputPipe {
    /// First member is the input plugin, the following ones are transformations.
    pub fn create(
        description: InputPipeDescription,
        registry: &Registry,
    ) -> PluginResult<InputPipe> {
        let name = description.name;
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
            name,
            priority: description.priority,
            input,
            transformations,
        })
    }

    pub fn spawn(
        self,
        sender: Sender<InputEvent>,
        stop: Arc<AtomicBool>,
    ) -> PluginResult<JoinHandle<()>> {
        let name = self.name.clone();
        spawn(&name, move || self.run(sender, &stop))
    }

    fn run(mut self, sender: Sender<InputEvent>, stop: &AtomicBool) {
        while !stop.load(Ordering::SeqCst) {
            let frame = match self.next_frame() {
                Ok(Some(frame)) => frame,
                Ok(None) => continue,
                Err(err) => {
                    eprintln!("[{}] {}. Pausing pipe.", self.name, err);
                    sleep_unless_stopped(stop, ERROR_BACKOFF);
                    continue;
                }
            };
            let event = InputEvent {
                priority: self.priority,
                data: Arc::new(frame),
            };
            if sender.send(event).is_err() {
                break; // engine thread ended
            }
        }
    }

    fn next_frame(&mut self) -> PluginResult<Option<Frame>> {
        let mut frame = match self.input.get() {
            Ok(Some(frame)) => frame,
            Ok(None) => return Ok(None),
            Err(err) => return plugin_err!("Failed getting data from '{}': {}", self.input, err),
        };
        for transformation in &self.transformations {
            frame = match transformation.transform(&frame) {
                Ok(frame) => frame,
                Err(err) => {
                    return plugin_err!(
                        "Failed transforming data in '{}': {}",
                        transformation,
                        err
                    );
                }
            };
        }
        Ok(Some(frame))
    }
}
