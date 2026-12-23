//! Standalone test input. No 1C SDK, installation or dynamic loading.
#![cfg_attr(not(test), no_std)]

#[cfg(not(test))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

#[no_mangle]
pub extern "C" fn rentgen_delivery_days(distance: u32) -> u32 {
    distance.saturating_add(if cfg!(revised) { 3 } else { 1 })
}

#[no_mangle]
pub extern "C" fn rentgen_delivery_fee(distance: u32) -> u32 {
    distance.saturating_mul(7)
}

#[test]
fn delivery_oracle() {
    assert_eq!(
        rentgen_delivery_days(10),
        if cfg!(revised) { 13 } else { 11 }
    );
    assert_eq!(rentgen_delivery_days(u32::MAX), u32::MAX);
    assert_eq!(rentgen_delivery_fee(10), 70);
    assert_eq!(rentgen_delivery_fee(u32::MAX), u32::MAX);
}
