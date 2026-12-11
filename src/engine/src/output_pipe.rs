use lightoros_plugin_base::output::PluginOutputTrait;
use lightoros_plugin_base::transform::PluginTransformTrait;

use super::registry::*;
use super::*;

/// Transformations followed by an output plugin, runs in its own thread and gets frames from the engine.
pub(crate) struct OutputPipe {
    name: String,
    receiver: Receiver<Arc<Frame>>,
    output: Plugin<dyn PluginOutputTrait>,
    transformations: Vec<Plugin<dyn PluginTransformTrait>>,
}

impl OutputPipe {
    /// Last member is the output plugin, the ones before are transformations.
    pub fn create(
        description: OutputPipeDescription,
        receiver: Receiver<Arc<Frame>>,
        registry: &Registry,
    ) -> PluginResult<OutputPipe> {
        let name = description.name;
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
            name,
            receiver,
            output,
            transformations,
        })
    }

    pub fn spawn(self) -> PluginResult<JoinHandle<()>> {
        let name = self.name.clone();
        spawn(&name, move || self.run())
    }

    fn run(mut self) {
        let mut paused_until: Option<Instant> = None;
        // ends when the engine thread ends and drops the sender
        while let Ok(frame) = self.receiver.recv() {
            if paused_until.is_some_and(|until| Instant::now() < until) {
                continue; // drop frames while paused after an error
            }
            paused_until = None;
            if let Err(err) = self.send(&frame) {
                eprintln!("[{}] {}. Pausing pipe.", self.name, err);
                paused_until = Some(Instant::now() + ERROR_BACKOFF);
            }
        }
    }

    fn send(&mut self, frame: &Frame) -> PluginResult<()> {
        let mut transformed: Option<Frame> = None;
        for transformation in &self.transformations {
            let input = transformed.as_ref().unwrap_or(frame);
            transformed = match transformation.transform(input) {
                Ok(frame) => Some(frame),
                Err(err) => {
                    return plugin_err!(
                        "Failed transforming data in '{}': {}",
                        transformation,
                        err
                    );
                }
            };
        }
        match self.output.send(transformed.as_ref().unwrap_or(frame)) {
            Ok(()) => Ok(()),
            Err(err) => plugin_err!("Failed sending data to '{}': {}", self.output, err),
        }
    }
}
