use esp_hal::{
    peripherals::{ADC1, RNG, RSA, SHA},
    rng::{Trng, TrngSource},
};

use mbedtls_rs::Tls;
use mbedtls_rs::sys::hook::backend::esp::EspAccel;
use mbedtls_rs::sys::hook::backend::esp::EspAccelQueue;

macro_rules! mk_static {
    ($t:ty, $val:expr) => {{
        static STATIC_CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        #[deny(unused_attributes)]
        let x = STATIC_CELL.uninit().write($val);
        x
    }};
}

pub fn init(
    rng: RNG<'static>,
    adc1: ADC1<'static>,
    sha: SHA<'static>,
    rsa: RSA<'static>,
) -> &'static Tls<'static> {
    let _trng_source = TrngSource::new(rng, adc1);
    let trng = mk_static!(Trng, Trng::try_new().unwrap());

    let accel = mk_static!(EspAccel, EspAccel::new(sha, rsa));
    let _accel_queue = mk_static!(EspAccelQueue<'static, 'static>, accel.start());

    mk_static!(Tls, Tls::new(trng).unwrap())
}
