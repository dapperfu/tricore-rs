//! The peripheral models of a device: a table from the module type of the definition to a
//! constructor.
use crate::McuOptions;
use periph_analog::{Convctrl, Evadc, EvadcConfig};
use periph_can::{Mcmcan, McmcanConfig};
use periph_flash::flash::{self, Dmu, Pfi, Timing};
use periph_flash::{fce::Fce, mtu, mtu::Mtu, sbcu::Sbcu, smu, smu::Smu, storage::Storage};
use periph_irq::{Dma, DmaConfig, Router, RouterConfig};
use periph_port::{Family, PortDef, PortModule};
use periph_serial::{Asclin, I2c, Qspi};
use periph_system::{Cbs, Pms, Scu, Stm};
use periph_timer::{Ccu6, Ccu6Unit, Gpt12, Gtm, GtmDevice};
use sim_definition::{Device, Peripheral as Definition};
use sim_periph::Peripheral;

/// A model. Those with an interface beyond the common contract keep their type.
pub(crate) enum Model {
    Plain(Box<dyn Peripheral>),
    Router(Box<Router>),
    Dma(Box<Dma>),
    Dmu(Box<Dmu>),
    Sbcu(Box<Sbcu>),
}

impl Model {
    pub fn get(&self) -> &dyn Peripheral {
        match self {
            Model::Plain(m) => m.as_ref(),
            Model::Router(m) => m.as_ref(),
            Model::Dma(m) => m.as_ref(),
            Model::Dmu(m) => m.as_ref(),
            Model::Sbcu(m) => m.as_ref(),
        }
    }
    pub fn get_mut(&mut self) -> &mut dyn Peripheral {
        match self {
            Model::Plain(m) => m.as_mut(),
            Model::Router(m) => m.as_mut(),
            Model::Dma(m) => m.as_mut(),
            Model::Dmu(m) => m.as_mut(),
            Model::Sbcu(m) => m.as_mut(),
        }
    }
}

pub(crate) struct Module {
    pub name: String,
    pub kind: String,
    pub base: u32,
    pub size: u32,
    pub model: Model,
}

/// Number of an instance: 3 for `ASCLIN3`.
fn index(name: &str) -> u8 {
    let digits = name.trim_start_matches(|c: char| !c.is_ascii_digit());
    digits.parse().unwrap_or(0)
}

/// What the constructors know.
struct Parts<'a> {
    family: Family,
    device: &'a Device,
    options: &'a McuOptions,
}

impl Parts<'_> {
    /// The choice for this device out of those for TC33x, TC36x, TC37x, TC38x and TC39x.
    fn pick<T>(&self, choices: [T; 5]) -> T {
        let [tc33x, tc36x, tc37x, tc38x, tc39x] = choices;
        match self.family {
            Family::Tc33x => tc33x,
            Family::Tc36x => tc36x,
            Family::Tc37x => tc37x,
            Family::Tc38x => tc38x,
            Family::Tc39x => tc39x,
        }
    }

    fn system(&self) -> periph_system::Device {
        use periph_system::Device as System;
        let mut system = self.pick([
            System::tc33x(),
            System::tc36x(),
            System::tc37x(),
            System::tc38x(),
            System::tc39x(),
        ]);
        let silicon = &self.device.silicon;
        system.crystal_hz = match self.options.crystal_hz {
            Some(hz) => hz,
            None => silicon.default_crystal_hz.into(),
        };
        let package = self.options.package.as_deref();
        let fits = |p: &str| package.is_none_or(|wanted| wanted == p);
        if let Some(variant) = silicon.variant.iter().find(|v| fits(&v.package)) {
            system.chip_id = variant.chip_id;
        }
        system
    }

    fn bonded(&self, port: u8) -> u16 {
        let package = self.options.package.as_deref();
        let package = package.and_then(|name| self.device.package(name));
        let pins = (0..16).filter(|pin| {
            let name = format!("P{port:02}.{pin}");
            package.is_none_or(|p| p.is_bonded(&name))
        });
        pins.fold(0, |mask, pin| mask | 1 << pin)
    }
}

type Constructor = fn(&Parts, &Definition) -> Option<Model>;

fn plain(model: impl Peripheral + 'static) -> Option<Model> {
    Some(Model::Plain(Box::new(model)))
}

const MODELS: &[(&str, Constructor)] = &[
    ("ASCLIN", |_, _| plain(Asclin::new())),
    ("CAN", |p, m| {
        let n = index(&m.name);
        let has_ttcan = n == 0 && p.family != Family::Tc33x;
        plain(Mcmcan::new(McmcanConfig::new(n, has_ttcan)))
    }),
    ("CBS", |_, _| plain(Cbs::new())),
    ("CCU6", |_, m| {
        plain(Ccu6::new(match index(&m.name) {
            60 => Ccu6Unit::Ccu60,
            _ => Ccu6Unit::Ccu61,
        }))
    }),
    ("CONVCTRL", |_, _| plain(Convctrl::new())),
    ("DAM", |_, _| plain(Storage::dam())),
    ("DMA", |p, _| {
        let config = p.pick([
            DmaConfig::TC33X,
            DmaConfig::TC36X,
            DmaConfig::TC37X,
            DmaConfig::TC38X,
            DmaConfig::TC39X,
        ]);
        Some(Model::Dma(Box::new(Dma::new(config))))
    }),
    ("DMU", |p, _| {
        let banks = p.pick([
            flash::TC33X_BANKS,
            flash::TC36X_BANKS,
            flash::TC37X_BANKS,
            flash::TC38X_BANKS,
            flash::TC39X_BANKS,
        ]);
        Some(Model::Dmu(Box::new(Dmu::new(banks, Timing::DATA_SHEET))))
    }),
    ("DOM", |_, _| plain(Storage::dom())),
    ("EVADC", |p, _| {
        let volts = p.options.vext_microvolts;
        plain(Evadc::new(p.pick([
            EvadcConfig::tc33x(volts, volts),
            EvadcConfig::tc36x(volts, volts),
            EvadcConfig::tc37x(volts, volts),
            EvadcConfig::tc38x(volts, volts),
            EvadcConfig::tc39x(volts, volts),
        ])))
    }),
    ("FCE", |_, _| plain(Fce::new())),
    ("FSI", |_, _| plain(Storage::fsi())),
    ("GPT12", |_, _| plain(Gpt12::new())),
    ("GTM", |p, _| {
        let device = p.pick([
            GtmDevice::Tc33x,
            GtmDevice::Tc36x,
            GtmDevice::Tc37x,
            GtmDevice::Tc38x,
            GtmDevice::Tc39x,
        ]);
        plain(Gtm::new(device))
    }),
    ("I2C", |_, _| plain(I2c::new())),
    ("INT", |p, _| {
        let config = p.pick([
            RouterConfig::TC33X,
            RouterConfig::TC36X,
            RouterConfig::TC37X,
            RouterConfig::TC38X,
            RouterConfig::TC39X,
        ]);
        Some(Model::Router(Box::new(Router::new(config))))
    }),
    ("IOM", |_, _| plain(Storage::iom())),
    ("LMU", |_, _| plain(Storage::lmu())),
    ("MTU", |p, _| {
        let memories = p.pick([
            mtu::TC33X_MEMORIES,
            mtu::TC36X_MEMORIES,
            mtu::TC37X_MEMORIES,
            mtu::TC38X_MEMORIES,
            mtu::TC39X_MEMORIES,
        ]);
        plain(Mtu::new(memories))
    }),
    ("PFI", |_, _| plain(Pfi::new())),
    ("PMS", |p, _| plain(Pms::new(&p.system()))),
    ("PMU", |_, _| plain(Storage::pmu())),
    ("PORT", |p, m| {
        let port = index(&m.name);
        plain(PortModule::new(PortDef::new(
            p.family,
            port,
            p.bonded(port),
        )?))
    }),
    ("QSPI", |_, _| plain(Qspi::new())),
    ("SBCU", |_, _| Some(Model::Sbcu(Box::new(Sbcu::new())))),
    ("SCU", |p, _| plain(Scu::new(p.system()))),
    ("SMU", |p, _| {
        let alarms = p.pick([
            smu::TC33X_ALARMS,
            smu::TC36X_ALARMS,
            smu::TC37X_ALARMS,
            smu::TC38X_ALARMS,
            smu::TC39X_ALARMS,
        ]);
        plain(Smu::new(alarms))
    }),
    ("STM", |_, _| plain(Stm::new())),
];

/// The family of a device, if the models have its tables.
///
/// Requirements: None
/// Plans: 34@plans/20270101_114755_tc36x-tc38x-device-models.md
pub(crate) fn family(device: &Device) -> Result<Family, String> {
    match device.name() {
        "TC33x" => Ok(Family::Tc33x),
        "TC36x" => Ok(Family::Tc36x),
        "TC37x" => Ok(Family::Tc37x),
        "TC38x" => Ok(Family::Tc38x),
        "TC39x" => Ok(Family::Tc39x),
        other => Err(format!(
            "{other} has a definition, but the peripheral models have no configuration for it"
        )),
    }
}

/// All modules with a model, in the order of the definition. The others stay out.
pub(crate) fn build(device: &Device, options: &McuOptions) -> Result<Vec<Module>, String> {
    let parts = Parts {
        family: family(device)?,
        device,
        options,
    };
    let modules = device.silicon.peripheral.iter().filter_map(|definition| {
        let (_, make) = MODELS.iter().find(|(kind, _)| *kind == definition.kind)?;
        let model = make(&parts, definition)?;
        let size = match model {
            // The router also has the SRC registers, which are a module of their own in the data.
            Model::Router(_) => 0x3000,
            _ => definition.size,
        };
        Some(Module {
            name: definition.name.clone(),
            kind: definition.kind.clone(),
            base: definition.base,
            size,
            model,
        })
    });
    Ok(modules.collect())
}
