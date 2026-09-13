/// Linux evdev KEY_* codes used by zwp_virtual_keyboard.
pub fn vk_to_evdev(vk: u32, extended: bool) -> Option<u16> {
    Some(match (vk, extended) {
        (0x1B, _) => 1,   // ESC
        (0x31, _) => 2,   // 1
        (0x32, _) => 3,
        (0x33, _) => 4,
        (0x34, _) => 5,
        (0x35, _) => 6,
        (0x36, _) => 7,
        (0x37, _) => 8,
        (0x38, _) => 9,
        (0x39, _) => 10,
        (0x30, _) => 11,  // 0
        (0xBD, _) => 12,  // - =
        // JIS Windows OEM keys (not US):
        //   @`  [ {  ] }  ;+  :*  ^~  ¥|  ろ_
        (0xC0, _) => 26,  // VK_OEM_3  → @ `
        (0xDB, _) => 27,  // VK_OEM_4  → [ {
        (0xDD, _) => 43,  // VK_OEM_6  → ] }
        (0xBB, _) => 39,  // VK_OEM_PLUS → ; +
        (0xBA, _) => 40,  // VK_OEM_1  → : *
        (0xDE, _) => 13,  // VK_OEM_7  → ^ ~
        (0xDC, _) => 124, // VK_OEM_5  → ¥ |
        (0xE2, _) => 89,  // VK_OEM_102 → ろ _
        (0xF3, _) => 85,  // 半角/全角
        (0xF4, _) => 85,
        (0x08, _) => 14,  // backspace
        (0x09, _) => 15,  // tab
        (0x51, _) => 16,  // Q
        (0x57, _) => 17,
        (0x45, _) => 18,
        (0x52, _) => 19,
        (0x54, _) => 20,
        (0x59, _) => 21,
        (0x55, _) => 22,
        (0x49, _) => 23,
        (0x4F, _) => 24,
        (0x50, _) => 25,
        (0x0D, false) => 28, // enter
        (0x0D, true) => 96,  // kp enter
        (0x11, false) => 29, // ctrl (left if not extended)
        (0x11, true) => 97,  // right ctrl
        (0xA2, _) => 29,     // LCONTROL
        (0xA3, _) => 97,
        (0x41, _) => 30, // A
        (0x53, _) => 31,
        (0x44, _) => 32,
        (0x46, _) => 33,
        (0x47, _) => 34,
        (0x48, _) => 35,
        (0x4A, _) => 36,
        (0x4B, _) => 37,
        (0x4C, _) => 38,
        (0x10, false) => 42, // shift
        (0xA0, _) => 42,     // LSHIFT
        (0xA1, _) => 54,     // RSHIFT
        (0x15, _) => 90,  // kana / hiragana-katakana
        (0x19, _) => 91,  // kanji
        (0x1C, _) => 92,  // henkan
        (0x1D, _) => 94,  // muhenkan
        (0x5A, _) => 44, // Z
        (0x58, _) => 45,
        (0x43, _) => 46,
        (0x56, _) => 47,
        (0x42, _) => 48,
        (0x4E, _) => 49,
        (0x4D, _) => 50,
        (0xBC, _) => 51, // ,
        (0xBE, _) => 52, // .
        (0xBF, _) => 53, // /
        (0x14, _) => 58, // capslock
        (0x12, false) => 56, // alt
        (0x12, true) => 100, // right alt
        (0xA4, _) => 56,     // LMENU
        (0xA5, _) => 100,
        (0x20, _) => 57, // space
        (0x70, _) => 59, // F1
        (0x71, _) => 60,
        (0x72, _) => 61,
        (0x73, _) => 62,
        (0x74, _) => 63,
        (0x75, _) => 64,
        (0x76, _) => 65,
        (0x77, _) => 66,
        (0x78, _) => 67,
        (0x79, _) => 68, // F10
        (0x7A, _) => 87, // F11
        (0x7B, _) => 88, // F12
        (0x90, _) => 69, // numlock
        (0x91, _) => 70, // scrollock
        (0x24, true) => 102, // home
        (0x26, true) => 103, // up
        (0x21, true) => 104, // pageup
        (0x25, true) => 105, // left
        (0x27, true) => 106, // right
        (0x23, true) => 107, // end
        (0x28, true) => 108, // down
        (0x22, true) => 109, // pagedown
        (0x2D, true) => 110, // insert
        (0x2E, true) => 111, // delete
        (0x24, false) => 71, // kp 7 / home
        (0x26, false) => 72,
        (0x21, false) => 73,
        (0x25, false) => 75,
        (0x27, false) => 77,
        (0x23, false) => 79,
        (0x28, false) => 80,
        (0x22, false) => 81,
        (0x2D, false) => 82,
        (0x2E, false) => 83,
        (0x5B, _) => 125, // left meta
        (0x5C, _) => 126, // right meta
        (0x5D, _) => 127, // menu
        (0x2C, _) => 99,  // print screen (sysrq-ish)
        (0x13, _) => 119, // pause
        (0x14C, _) => 0,  // unused
        _ => return None,
    })
}

/// XKB modifier mask: Shift=1 Caps=2 Ctrl=4 Alt=8 Mod4=64
pub fn modifiers_from_keys(shift: bool, caps: bool, ctrl: bool, alt: bool, logo: bool) -> u32 {
    let mut m = 0u32;
    if shift {
        m |= 1;
    }
    if caps {
        m |= 2;
    }
    if ctrl {
        m |= 4;
    }
    if alt {
        m |= 8;
    }
    if logo {
        m |= 64;
    }
    m
}
