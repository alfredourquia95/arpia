//! Sondas Android del host para el panel: estado térmico (`AThermalManager`,
//! NDK API 30+) y batería (`BatteryManager` vía JNI).
//!
//! Son el respaldo cuando SELinux bloquea `/sys/class/thermal` y
//! `/sys/class/power_supply` en el dominio de la app. En el host de
//! escritorio (oráculo `arpia-inspect`) devuelven `None`: las APIs solo
//! existen en Android y se validan en la tablet.
//!
//! Sin NSH: el engine usa `libc` (dlopen de `libandroid.so`) y `jni` +
//! `ndk-context` (el contexto de aplicación que NSH inicializa antes de
//! correr el código de la app).

use crate::services::host_probe::{AndroidThermalStatus, BatteryStatus};

/// Resultado de la sonda térmica Android.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct AndroidThermal {
    /// Estado de estrangulamiento térmico (`AThermalManager`).
    pub status: Option<AndroidThermalStatus>,
    /// Presión térmica a 10 s (`AThermal_getThermalHeadroom`): 0.0 lejos
    /// del umbral severo, 1.0 = severo, >1.0 más allá. Pese al nombre de la
    /// API, crece con la carga térmica.
    pub thermal_pressure: Option<f32>,
}

#[cfg(not(target_os = "android"))]
pub(crate) fn thermal() -> AndroidThermal {
    AndroidThermal::default()
}

#[cfg(not(target_os = "android"))]
pub(crate) fn battery() -> Option<BatteryStatus> {
    None
}

#[cfg(target_os = "android")]
pub(crate) fn thermal() -> AndroidThermal {
    imp::thermal()
}

#[cfg(target_os = "android")]
pub(crate) fn battery() -> Option<BatteryStatus> {
    imp::battery()
}

#[cfg(target_os = "android")]
mod imp {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use jni::objects::{JObject, JValue};
    use jni::vm::JavaVM;
    use jni::{Env, jni_sig, jni_str};

    use super::AndroidThermal;
    use crate::services::host_probe::{AndroidThermalStatus, BatteryStatus};

    /// Símbolos de `AThermalManager` ya resueltos. El handle de
    /// `libandroid.so` no se cierra: vive lo que vive el proceso.
    struct ThermalApi {
        acquire: unsafe extern "C" fn() -> *mut c_void,
        status: unsafe extern "C" fn(*mut c_void) -> i32,
        headroom: Option<unsafe extern "C" fn(*mut c_void, i32) -> f32>,
        release: unsafe extern "C" fn(*mut c_void),
    }

    fn thermal_api() -> Option<&'static ThermalApi> {
        static API: OnceLock<Option<ThermalApi>> = OnceLock::new();
        API.get_or_init(|| {
            // SAFETY: dlopen/dlsym de libandroid.so; los símbolos se
            // convierten a las firmas C documentadas por el NDK (API 30+).
            unsafe {
                let lib = libc::dlopen(c"libandroid.so".as_ptr(), libc::RTLD_LAZY);
                if lib.is_null() {
                    return None;
                }
                let acquire = libc::dlsym(lib, c"AThermal_acquireManager".as_ptr());
                let status = libc::dlsym(lib, c"AThermal_getCurrentThermalStatus".as_ptr());
                let release = libc::dlsym(lib, c"AThermal_releaseManager".as_ptr());
                if acquire.is_null() || status.is_null() || release.is_null() {
                    return None;
                }
                let headroom_sym = libc::dlsym(lib, c"AThermal_getThermalHeadroom".as_ptr());
                let headroom =
                    (!headroom_sym.is_null()).then(|| {
                        std::mem::transmute::<
                            *mut c_void,
                            unsafe extern "C" fn(*mut c_void, i32) -> f32,
                        >(headroom_sym)
                    });
                Some(ThermalApi {
                    acquire: std::mem::transmute::<
                        *mut c_void,
                        unsafe extern "C" fn() -> *mut c_void,
                    >(acquire),
                    status: std::mem::transmute::<
                        *mut c_void,
                        unsafe extern "C" fn(*mut c_void) -> i32,
                    >(status),
                    headroom,
                    release: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void)>(
                        release,
                    ),
                })
            }
        })
        .as_ref()
    }

    pub(super) fn thermal() -> AndroidThermal {
        let Some(api) = thermal_api() else {
            return AndroidThermal::default();
        };
        // SAFETY: el manager se adquiere con el símbolo de libandroid.so,
        // se consulta mientras vive y se libera en el mismo ámbito.
        unsafe {
            let manager = (api.acquire)();
            if manager.is_null() {
                return AndroidThermal::default();
            }
            let status = AndroidThermalStatus::from_raw((api.status)(manager));
            let thermal_pressure = api.headroom.and_then(|get| {
                let value = get(manager, 10);
                (value.is_finite() && value >= 0.0).then(|| (value * 1000.0).round() / 1000.0)
            });
            (api.release)(manager);
            AndroidThermal {
                status,
                thermal_pressure,
            }
        }
    }

    pub(super) fn battery() -> Option<BatteryStatus> {
        // `android_context()` hace panic si NSH no llegó a inicializarlo; la
        // sonda es best-effort y nunca debe tumbar al monitor.
        let Ok(ctx) = std::panic::catch_unwind(ndk_context::android_context) else {
            return None;
        };
        // SAFETY: NSH inicializó ndk-context con el JavaVM del proceso antes
        // de correr el código de la app (`nsh-platform-android` context.rs).
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) };
        vm.attach_current_thread(|env| -> jni::errors::Result<Option<BatteryStatus>> {
            match read_battery(env, ctx.context()) {
                Ok(battery) => Ok(battery),
                Err(_) => {
                    // Un error JNI puede dejar una excepción Java pendiente; se
                    // limpia para que el hilo quede sano en la próxima muestra.
                    env.exception_clear();
                    Ok(None)
                }
            }
        })
        .ok()
        .flatten()
    }

    fn read_battery(
        env: &mut Env<'_>,
        context: *mut c_void,
    ) -> jni::errors::Result<Option<BatteryStatus>> {
        // IntentFilter(Intent.ACTION_BATTERY_CHANGED): la lectura sticky no
        // registra receptor; el filtro es un broadcast de sistema, así que
        // no necesita flags de exportación en Android 14+.
        let filter_class = env.find_class(jni_str!("android/content/IntentFilter"))?;
        let action = env.new_string("android.intent.action.BATTERY_CHANGED")?;
        let filter = env.new_object(
            &filter_class,
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        // SAFETY: el contexto es una referencia global de la aplicación que
        // ndk-context guarda para toda la vida del proceso.
        let context_obj = unsafe { JObject::from_raw(env, context.cast()) };
        let intent = env
            .call_method(
                &context_obj,
                jni_str!("registerReceiver"),
                jni_sig!(
                    "(Landroid/content/BroadcastReceiver;Landroid/content/IntentFilter;)Landroid/content/Intent;"
                ),
                &[JValue::Object(&JObject::null()), JValue::Object(&filter)],
            )?
            .l()?;
        if intent.is_null() {
            return Ok(None);
        }

        let temperature = int_extra(env, &intent, "temperature", i32::MIN)?;
        let level = int_extra(env, &intent, "level", -1)?;
        let scale = int_extra(env, &intent, "scale", -1)?;
        let status_raw = int_extra(env, &intent, "status", -1)?;
        let voltage_mv = int_extra(env, &intent, "voltage", -1)?;

        // BatteryManager.EXTRA_TEMPERATURE: décimas de °C.
        let temp_c = (temperature != i32::MIN && (-400..=1000).contains(&temperature))
            .then(|| temperature as f32 / 10.0);
        let capacity_pct = (level >= 0 && scale > 0 && level <= scale)
            .then(|| ((f64::from(level) * 100.0 / f64::from(scale)).round() as u8).min(100));
        let status = match status_raw {
            2 => Some("Charging".to_owned()),
            3 => Some("Discharging".to_owned()),
            4 => Some("Not charging".to_owned()),
            5 => Some("Full".to_owned()),
            _ => None,
        };
        // BatteryManager.EXTRA_VOLTAGE: milivoltios.
        let voltage_v = (1..20_000)
            .contains(&voltage_mv)
            .then(|| voltage_mv as f32 / 1000.0);

        if capacity_pct.is_none() && status.is_none() && temp_c.is_none() && voltage_v.is_none() {
            return Ok(None);
        }
        Ok(Some(BatteryStatus {
            capacity_pct,
            status,
            temp_c,
            voltage_v,
            power_w: None,
        }))
    }

    fn int_extra(
        env: &mut Env<'_>,
        intent: &JObject<'_>,
        key: &str,
        default: i32,
    ) -> jni::errors::Result<i32> {
        let key = env.new_string(key)?;
        env.call_method(
            intent,
            jni_str!("getIntExtra"),
            jni_sig!("(Ljava/lang/String;I)I"),
            &[JValue::Object(&key), JValue::Int(default)],
        )?
        .i()
    }
}
