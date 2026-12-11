#![cfg(target_os = "linux")]

use lightoros_plugin_base::input::{CreateInputPluginResult, PluginInputTrait};
use lightoros_plugin_base::*;

use std::fs::File;
use std::os::fd::AsRawFd;

use serde::Deserialize;
use std::fs::OpenOptions;

const NAME: &str = "FramebufferScreenGrabberInput";

const FBIOGET_VSCREENINFO: u32 = 0x4600;
const FBIOGET_FSCREENINFO: u32 = 0x4602;

#[derive(Deserialize, Debug)]
struct Config {
    path: String,
    delay_frame: u64,
}

struct FramebufferScreenGrabberInput {
    config: Config,
    logger: Logger,
}

impl FramebufferScreenGrabberInput {
    fn create(config: &serde_json::Value) -> CreateInputPluginResult {
        let config = plugin_config_or_return!(config.clone());

        let plugin = FramebufferScreenGrabberInput {
            config,
            logger: Logger::new(NAME.to_string()),
        };

        Ok(Box::new(plugin))
    }
}

impl std::fmt::Display for FramebufferScreenGrabberInput {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl FramebufferScreenGrabberInput {
    fn open(&self) -> PluginResult<(File, fb_var_screeninfo, fb_fix_screeninfo)> {
        let fb = match OpenOptions::new().read(true).open(&self.config.path) {
            Ok(fb) => fb,
            Err(err) => {
                return plugin_err!(
                    "Error opening the framebuffer {}: {}",
                    self.config.path,
                    err
                );
            }
        };
        let mut vinfo = fb_var_screeninfo::default();
        let mut finfo = fb_fix_screeninfo::default();
        // Safety: the structs match the kernel's fb.h layout, the fd is open
        let ok = unsafe {
            libc::ioctl(fb.as_raw_fd(), FBIOGET_VSCREENINFO as _, &mut vinfo) == 0
                && libc::ioctl(fb.as_raw_fd(), FBIOGET_FSCREENINFO as _, &mut finfo) == 0
        };
        if !ok {
            let err = std::io::Error::last_os_error();
            return plugin_err!(
                "Could not get screen information of {}: {}",
                self.config.path,
                err
            );
        }
        if vinfo.bits_per_pixel < 24 {
            return plugin_err!(
                "Unsupported color depth {} bit, at least 24 needed",
                vinfo.bits_per_pixel
            );
        }
        Ok((fb, vinfo, finfo))
    }
}

impl PluginInputTrait for FramebufferScreenGrabberInput {
    fn init(&mut self) -> PluginResult<()> {
        let (_, vinfo, _) = self.open()?;
        self.logger.debug(&format!(
            "Opened framebuffer '{}' with resolution: {}x{}@{}bit",
            self.config.path, vinfo.xres, vinfo.yres, vinfo.bits_per_pixel
        ));
        Ok(())
    }

    fn get(&mut self) -> PluginResult<Option<Frame>> {
        let (fb, vinfo, finfo) = self.open()?;

        let bytes_per_pixel = (vinfo.bits_per_pixel / 8) as usize;
        let line_length = finfo.line_length as usize;
        let (width, height) = (vinfo.xres as usize, vinfo.yres as usize);
        let data_size = line_length * height;
        // byte position of each color inside a pixel
        let (r, g, b) = (
            (vinfo.red.offset / 8) as usize,
            (vinfo.green.offset / 8) as usize,
            (vinfo.blue.offset / 8) as usize,
        );
        if r.max(g).max(b) >= bytes_per_pixel || width * bytes_per_pixel > line_length {
            return plugin_err!("Unsupported framebuffer layout");
        }

        // Safety: read-only private mapping of the framebuffer, unmapped below
        let fbp = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                data_size,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                fb.as_raw_fd(),
                0,
            )
        };
        if fbp == libc::MAP_FAILED {
            let err = std::io::Error::last_os_error();
            return plugin_err!("Could not map framebuffer {}: {}", self.config.path, err);
        }
        // Safety: mapping is data_size bytes long
        let raw = unsafe { std::slice::from_raw_parts(fbp as *const u8, data_size) };

        let mut data_out: Vec<RGB> = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let idx = y * line_length + x * bytes_per_pixel;
                data_out.push(RGB {
                    r: raw[idx + r],
                    g: raw[idx + g],
                    b: raw[idx + b],
                });
            }
        }

        // Safety: unmapping what was mapped above, raw is not used afterwards
        unsafe { libc::munmap(fbp, data_size) };

        std::thread::sleep(std::time::Duration::from_millis(self.config.delay_frame));
        Ok(Some(Frame::image(data_out, width, height)?))
    }
}

export_plugin!(input, NAME, FramebufferScreenGrabberInput::create);

#[repr(C)]
#[derive(Clone, Default, Debug)]
pub struct fb_bitfield {
    pub offset: u32,    /* beginning of bitfield */
    pub length: u32,    /* length of bitfield */
    pub msb_right: u32, /* != 0 : Most significant bit is right */
}

#[repr(C)]
#[derive(Clone, Default, Debug)]
pub struct fb_fix_screeninfo {
    pub id: [u8; 16],       /* identification string eg "TT Builtin" */
    pub smem_start: u64,    /* Start of frame buffer mem (physical address) */
    pub smem_len: u32,      /* Length of frame buffer mem */
    pub r#type: u32,        /* see FB_TYPE_*                */
    pub type_aux: u32,      /* Interleave for interleaved Planes */
    pub visual: u32,        /* see FB_VISUAL_*              */
    pub xpanstep: u16,      /* zero if no hardware panning  */
    pub ypanstep: u16,      /* zero if no hardware panning  */
    pub ywrapstep: u16,     /* zero if no hardware panning  */
    pub line_length: u32,   /* length of a line in bytes    */
    pub mmio_start: u64,    /* Start of Memory Mapped I/O (physical address)  */
    pub mmio_len: u32,      /* Length of Memory Mapped I/O  */
    pub accel: u32,         /* Indicate to driver which specific chip/card we have    */
    pub capabilities: u16,  /* see FB_CAP_*                 */
    pub reserved: [u16; 2], /* Reserved for future compatibility */
}

#[repr(C)]
#[derive(Clone, Default, Debug)]
pub struct fb_var_screeninfo {
    pub xres: u32, /* visible resolution	*/
    pub yres: u32,
    pub xres_virtual: u32, /* virtual resolution	resolution */
    pub yres_virtual: u32,
    pub xoffset: u32, /* offset from virtual to visible */
    pub yoffset: u32,
    pub bits_per_pixel: u32, /* guess what */
    pub grayscale: u32,      /* 0 = color, 1 = grayscale,	 >1 = FOURCC */
    pub red: fb_bitfield,    /* bitfield in fb mem if true color, else only length is significant */
    pub green: fb_bitfield,
    pub blue: fb_bitfield,
    pub transp: fb_bitfield, /* transparency */
    pub nonstd: u32,         /* != 0 Non standard pixel format */
    pub activate: u32,       /* see FB_ACTIVATE_* */
    pub height: u32,         /* height of picture in mm */
    pub width: u32,          /* width of picture in mm */
    pub accel_flags: u32,    /* (OBSOLETE) see fb_info.flags */
    /* Timing: All values in pixclocks, except pixclock (of course) */
    pub pixclock: u32,     /* pixel clock in ps (pico seconds) */
    pub left_margin: u32,  /* time from sync to picture */
    pub right_margin: u32, /* time from picture to sync */
    pub upper_margin: u32, /* time from sync to picture */
    pub lower_margin: u32,
    pub hsync_len: u32,     /* length of horizontal sync */
    pub vsync_len: u32,     /* length of vertical sync */
    pub sync: u32,          /* see FB_SYNC_* */
    pub vmode: u32,         /* see FB_VMODE_* */
    pub rotate: u32,        /* angle we rotate counter clockwise */
    pub colorspace: u32,    /* colorspace for FOURCC-based modes */
    pub reserved: [u32; 4], /* Reserved for future compatibility */
}
