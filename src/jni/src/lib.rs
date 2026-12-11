#![cfg(target_os = "android")]
#![allow(non_snake_case)]

//! JNI bridge for the Android app (`de.gamadril.lightoros.MainActivity`).
//! The engine instance is stored in the Java field `long enginePtr`.

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JObject, JString};
use jni::{EnvUnowned, jni_str};

use lightoros_engine::*;

use log::*;

#[unsafe(no_mangle)]
pub extern "system" fn Java_de_gamadril_lightoros_MainActivity_createEngine<'local>(
    mut env: EnvUnowned<'local>,
    obj: JObject<'local>,
) {
    android_logger::init_once(android_logger::Config::default().with_max_level(LevelFilter::Debug));
    debug!("----------- CREATE ------------");
    env.with_env(|env| -> jni::errors::Result<()> {
        // Safety: enginePtr is a `long` field reserved for this native object
        unsafe { env.set_rust_field(&obj, jni_str!("enginePtr"), LightorosEngine::new()) }
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_de_gamadril_lightoros_MainActivity_destroyEngine<'local>(
    mut env: EnvUnowned<'local>,
    obj: JObject<'local>,
) {
    debug!("----------- DESTROY ------------");
    env.with_env(|env| -> jni::errors::Result<()> {
        // Safety: enginePtr was set by createEngine with a LightorosEngine
        let engine: LightorosEngine = unsafe { env.take_rust_field(&obj, jni_str!("enginePtr"))? };
        drop(engine);
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_de_gamadril_lightoros_MainActivity_startEngine<'local>(
    mut env: EnvUnowned<'local>,
    obj: JObject<'local>,
    config: JString<'local>,
    plugins_dir: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let config: String = config.mutf8_chars(env)?.into();
        let plugins_dir: String = plugins_dir.mutf8_chars(env)?.into();

        debug!("----------- START ------------");
        debug!("----------- PLUGINS_DIR: {} ------------", plugins_dir);

        // Safety: enginePtr was set by createEngine with a LightorosEngine
        let mut engine =
            unsafe { env.get_rust_field::<_, _, LightorosEngine>(&obj, jni_str!("enginePtr"))? };
        match engine.start(config, plugins_dir) {
            Ok(()) => debug!("INIT DONE!"),
            Err(e) => error!("ERROR: {}", e),
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}
