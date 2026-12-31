/* US ASCII policy for one direct input source. No kernel character policy. */
#ifndef KEYBOARD_LAYOUT_H
#define KEYBOARD_LAYOUT_H
#include <stdint.h>
#include <stdbool.h>
#include "lib/gultall.h"
typedef struct {
    uint8_t held[GULTALL_INPUT_KEY_BYTES];
    bool caps, num;
} keyboard_keys;
#ifdef SHELL_CONSUMER
enum { KEYBOARD_ESCAPE=27, KEYBOARD_UP=256, KEYBOARD_DOWN, KEYBOARD_LEFT, KEYBOARD_RIGHT };
#endif
static bool key_held(const keyboard_keys *k, unsigned code) {
    return code < 768 && (k->held[code / 8] & (1u << (code % 8)));
}
/* Returns ASCII, Backspace(8), Enter(10), or zero; shell builds also return
 * private arrow actions and Escape. Snapshot keys are installed
 * directly; only an observed fresh press toggles a lock. Explicit repeats apply
 * to held printable/editing keys. Duplicate downs have no typing effect. */
static unsigned keyboard_key_modifiers(keyboard_keys *k, unsigned code, int value, uint32_t mods) {
    if (code >= 768 || value < 0 || value > 2) return 0;
    bool held = key_held(k, code);
    if (value == 0) k->held[code / 8] &= ~(1u << (code % 8));
    else k->held[code / 8] |= 1u << (code % 8);
    if (value == 0 || (value == 1 && held) || (value == 2 && !held)) return 0;
    if (code == 58 || code == 69) {
        if (value == 1) {
            if (code == 58) k->caps = !k->caps;
            else k->num = !k->num;
        }
        return 0;
    }
    if(mods!=UINT32_MAX) {
        if(mods&252u)return 0;
    } else if (key_held(k,29) || key_held(k,97) || key_held(k,56) ||
        key_held(k,100) || key_held(k,125) || key_held(k,126)) return 0;
    bool shift = mods==UINT32_MAX ? (key_held(k,42) || key_held(k,54)) : (mods&3u)!=0;
    static const char letters[58] = {
        [16]='q',[17]='w',[18]='e',[19]='r',[20]='t',[21]='y',[22]='u',
        [23]='i',[24]='o',[25]='p',[30]='a',[31]='s',[32]='d',[33]='f',
        [34]='g',[35]='h',[36]='j',[37]='k',[38]='l',[44]='z',[45]='x',
        [46]='c',[47]='v',[48]='b',[49]='n',[50]='m'
    };
    if (code < sizeof letters && letters[code]) {
        unsigned ch = (unsigned)letters[code];
        return (shift != k->caps) ? ch - 'a' + 'A' : ch;
    }
    if (code >= 2 && code <= 13) {
        return (unsigned)(shift ? "!@#$%^&*()_+" : "1234567890-=")[code - 2];
    }
    switch(code) {
#ifdef SHELL_CONSUMER
    case 1: return KEYBOARD_ESCAPE;
    case 103: return KEYBOARD_UP;
    case 108: return KEYBOARD_DOWN;
    case 105: return KEYBOARD_LEFT;
    case 106: return KEYBOARD_RIGHT;
#endif
    case 14: return 8;
    case 28: case 96: return 10;
    case 57: return ' ';
    case 26: return shift ? '{' : '[';
    case 27: return shift ? '}' : ']';
    case 39: return shift ? ':' : ';';
    case 40: return shift ? '"' : '\'';
    case 41: return shift ? '~' : '`';
    case 43: return shift ? '|' : '\\';
    case 51: return shift ? '<' : ',';
    case 52: return shift ? '>' : '.';
    case 53: return shift ? '?' : '/';
    case 55: return '*';
    case 74: return '-';
    case 78: return '+';
    case 98: return '/';
    default:
        if (k->num && code >= 71 && code <= 83) {
            static const char keypad[] = "789-456+1230.";
            return (unsigned)keypad[code - 71];
        }
        return 0;
    }
}
static unsigned keyboard_key(keyboard_keys *k,unsigned code,int value) {return keyboard_key_modifiers(k,code,value,UINT32_MAX);}
#endif
