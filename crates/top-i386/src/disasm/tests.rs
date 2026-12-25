// SPDX-License-Identifier: MPL-2.0
//! Every opcode against the decoder, and hand-written encodings against the
//! opcode maps of the manual.

extern crate std;

use core::fmt::Write;
use std::string::{String, ToString};

use super::*;

/// Code size, offset, bytes and text.
type Case = (bool, u32, &'static [u8], &'static str);

const W: bool = false;
const D: bool = true;

#[rustfmt::skip]
const CASES: &[Case] = &[
    // Arithmetic and its immediate forms.
    (W, 0, &[0x00, 0xd8], "add al, bl"),
    (W, 0, &[0x01, 0x07], "add word ptr [bx], ax"),
    (D, 0, &[0x02, 0x08], "add cl, byte ptr [eax]"),
    (D, 0, &[0x03, 0xc1], "add eax, ecx"),
    (W, 0, &[0x04, 0x7f], "add al, 7fh"),
    (D, 0, &[0x05, 0x78, 0x56, 0x34, 0x12], "add eax, 12345678h"),
    (W, 0, &[0x09, 0xc8], "or ax, cx"),
    (W, 0, &[0x12, 0xe0], "adc ah, al"),
    (W, 0, &[0x1b, 0xd1], "sbb dx, cx"),
    (W, 0, &[0x25, 0x00, 0xff], "and ax, 0ff00h"),
    (W, 0, &[0x28, 0x1f], "sub byte ptr [bx], bl"),
    (D, 0, &[0x31, 0xc0], "xor eax, eax"),
    (W, 0, &[0x3c, 0x00], "cmp al, 0h"),
    (W, 0, &[0x80, 0xc1, 0x05], "add cl, 5h"),
    (W, 0, &[0x82, 0xc1, 0x05], "add cl, 5h"),
    (W, 0, &[0x81, 0x3f, 0x34, 0x12], "cmp word ptr [bx], 1234h"),
    (W, 0, &[0x83, 0xc0, 0xff], "add ax, 0ffffh"),
    (D, 0, &[0x83, 0xec, 0x10], "sub esp, 10h"),
    (D, 0, &[0x83, 0xe4, 0xf0], "and esp, 0fffffff0h"),
    // Stack and segment registers.
    (W, 0, &[0x06], "push es"),
    (W, 0, &[0x0e], "push cs"),
    (W, 0, &[0x17], "pop ss"),
    (W, 0, &[0x1f], "pop ds"),
    (W, 0, &[0x0f, 0xa0], "push fs"),
    (W, 0, &[0x0f, 0xa1], "pop fs"),
    (W, 0, &[0x0f, 0xa8], "push gs"),
    (W, 0, &[0x0f, 0xa9], "pop gs"),
    (W, 0, &[0x50], "push ax"),
    (D, 0, &[0x5f], "pop edi"),
    (W, 0, &[0x66, 0x55], "push ebp"),
    (D, 0, &[0x68, 0x01, 0x00, 0x00, 0x00], "push 1h"),
    (D, 0, &[0x6a, 0x80], "push 0ffffff80h"),
    (W, 0, &[0x6a, 0x10], "push 10h"),
    (W, 0, &[0x8f, 0x06, 0x00, 0x20], "pop word ptr [2000h]"),
    (W, 0, &[0x60], "pusha"),
    (D, 0, &[0x60], "pushad"),
    (W, 0, &[0x61], "popa"),
    (W, 0, &[0x66, 0x61], "popad"),
    (W, 0, &[0x9c], "pushf"),
    (D, 0, &[0x9c], "pushfd"),
    (W, 0, &[0x9d], "popf"),
    (D, 0, &[0x9d], "popfd"),
    (W, 0, &[0xc8, 0x10, 0x00, 0x01], "enter 10h, 1h"),
    (D, 0, &[0xc9], "leave"),
    // Decimal adjust, increment, multiply, divide.
    (W, 0, &[0x27], "daa"),
    (W, 0, &[0x2f], "das"),
    (W, 0, &[0x37], "aaa"),
    (W, 0, &[0x3f], "aas"),
    (W, 0, &[0xd4, 0x0a], "aam"),
    (W, 0, &[0xd5, 0x0a], "aad"),
    (W, 0, &[0xd4, 0x10], "aam 10h"),
    (W, 0, &[0x40], "inc ax"),
    (D, 0, &[0x49], "dec ecx"),
    (W, 0, &[0xfe, 0x07], "inc byte ptr [bx]"),
    (D, 0, &[0xff, 0x0b], "dec dword ptr [ebx]"),
    (D, 0, &[0x69, 0xc3, 0x00, 0x01, 0x00, 0x00], "imul eax, ebx, 100h"),
    (W, 0, &[0x6b, 0xc8, 0xfe], "imul cx, ax, 0fffeh"),
    (D, 0, &[0x0f, 0xaf, 0xc2], "imul eax, edx"),
    (W, 0, &[0xf6, 0xc3, 0x01], "test bl, 1h"),
    (W, 0, &[0xf7, 0xc8, 0x02, 0x00], "test ax, 2h"),
    (W, 0, &[0xf6, 0xd0], "not al"),
    (D, 0, &[0xf7, 0xd8], "neg eax"),
    (W, 0, &[0xf6, 0xe3], "mul bl"),
    (W, 0, &[0xf7, 0x2f], "imul word ptr [bx]"),
    (D, 0, &[0xf7, 0xf1], "div ecx"),
    (W, 0, &[0xf6, 0xfb], "idiv bl"),
    // Shifts.
    (W, 0, &[0xd0, 0xc0], "rol al, 1h"),
    (D, 0, &[0xd1, 0xc8], "ror eax, 1h"),
    (W, 0, &[0xd2, 0xd0], "rcl al, cl"),
    (W, 0, &[0xd3, 0xd8], "rcr ax, cl"),
    (W, 0, &[0xc0, 0xe0, 0x04], "shl al, 4h"),
    (W, 0, &[0xc0, 0xf0, 0x04], "shl al, 4h"),
    (D, 0, &[0xc1, 0xe8, 0x1f], "shr eax, 1fh"),
    (W, 0, &[0xc1, 0x3f, 0x02], "sar word ptr [bx], 2h"),
    (D, 0, &[0x0f, 0xa4, 0xd0, 0x04], "shld eax, edx, 4h"),
    (D, 0, &[0x0f, 0xa5, 0xd0], "shld eax, edx, cl"),
    (W, 0, &[0x0f, 0xac, 0x17, 0x08], "shrd word ptr [bx], dx, 8h"),
    (D, 0, &[0x0f, 0xad, 0xd0], "shrd eax, edx, cl"),
    // Data movement.
    (W, 0, &[0x86, 0xc4], "xchg ah, al"),
    (D, 0, &[0x87, 0x0a], "xchg dword ptr [edx], ecx"),
    (W, 0, &[0x91], "xchg ax, cx"),
    (D, 0, &[0x97], "xchg eax, edi"),
    (W, 0, &[0x90], "nop"),
    (W, 0, &[0x66, 0x90], "nop"),
    (W, 0, &[0x84, 0xc1], "test cl, al"),
    (D, 0, &[0x85, 0xc0], "test eax, eax"),
    (W, 0, &[0xa8, 0x80], "test al, 80h"),
    (D, 0, &[0xa9, 0x00, 0x00, 0x00, 0x80], "test eax, 80000000h"),
    (W, 0, &[0x88, 0x26, 0x34, 0x12], "mov byte ptr [1234h], ah"),
    (D, 0, &[0x89, 0xe5], "mov ebp, esp"),
    (W, 0, &[0x8a, 0x07], "mov al, byte ptr [bx]"),
    (W, 0, &[0x8c, 0xd8], "mov ax, ds"),
    (D, 0, &[0x8c, 0x20], "mov word ptr [eax], fs"),
    (W, 0, &[0x8e, 0xd0], "mov ss, ax"),
    (W, 0, &[0x8e, 0x07], "mov es, word ptr [bx]"),
    (W, 0, &[0xa0, 0x34, 0x12], "mov al, byte ptr [1234h]"),
    (D, 0, &[0xa1, 0x00, 0x00, 0x0a, 0x00], "mov eax, dword ptr [0a0000h]"),
    (W, 0, &[0x26, 0xa2, 0x00, 0x00], "mov byte ptr es:[0h], al"),
    (D, 0, &[0x67, 0xa3, 0xff, 0xff], "mov dword ptr [0ffffh], eax"),
    (W, 0, &[0xb4, 0x4c], "mov ah, 4ch"),
    (D, 0, &[0xbc, 0x00, 0x7c, 0x00, 0x00], "mov esp, 7c00h"),
    (W, 0, &[0xc6, 0x07, 0x00], "mov byte ptr [bx], 0h"),
    (D, 0, &[0xc7, 0x00, 0xef, 0xbe, 0xad, 0xde], "mov dword ptr [eax], 0deadbeefh"),
    (D, 0, &[0x0f, 0xb6, 0x03], "movzx eax, byte ptr [ebx]"),
    (W, 0, &[0x66, 0x0f, 0xb7, 0xc1], "movzx eax, cx"),
    (D, 0, &[0x0f, 0xbe, 0xc4], "movsx eax, ah"),
    (D, 0, &[0x0f, 0xbf, 0x0a], "movsx ecx, word ptr [edx]"),
    // Special registers.
    (W, 0, &[0x0f, 0x20, 0xc0], "mov eax, cr0"),
    (W, 0, &[0x0f, 0x21, 0xfb], "mov ebx, dr7"),
    (D, 0, &[0x0f, 0x22, 0xd8], "mov cr3, eax"),
    (D, 0, &[0x0f, 0x23, 0x01], "mov dr0, ecx"),
    (D, 0, &[0x0f, 0x24, 0xf0], "mov eax, tr6"),
    (D, 0, &[0x0f, 0x26, 0xf8], "mov tr7, eax"),
    // Address forms of 16 bits.
    (W, 0, &[0x8b, 0x00], "mov ax, word ptr [bx+si]"),
    (W, 0, &[0x8b, 0x01], "mov ax, word ptr [bx+di]"),
    (W, 0, &[0x8b, 0x02], "mov ax, word ptr [bp+si]"),
    (W, 0, &[0x8b, 0x03], "mov ax, word ptr [bp+di]"),
    (W, 0, &[0x8b, 0x04], "mov ax, word ptr [si]"),
    (W, 0, &[0x8b, 0x05], "mov ax, word ptr [di]"),
    (W, 0, &[0x8b, 0x46, 0x00], "mov ax, word ptr [bp]"),
    (W, 0, &[0x8b, 0x46, 0x7f], "mov ax, word ptr [bp+7fh]"),
    (W, 0, &[0x8b, 0x47, 0x80], "mov ax, word ptr [bx-80h]"),
    (W, 0, &[0x8b, 0x80, 0x00, 0x10], "mov ax, word ptr [bx+si+1000h]"),
    (W, 0, &[0x8b, 0x80, 0xfe, 0xff], "mov ax, word ptr [bx+si-2h]"),
    (D, 0, &[0x67, 0x8b, 0x07], "mov eax, dword ptr [bx]"),
    // Address forms of 32 bits.
    (D, 0, &[0x8b, 0x06], "mov eax, dword ptr [esi]"),
    (D, 0, &[0x8b, 0x45, 0x00], "mov eax, dword ptr [ebp]"),
    (D, 0, &[0x8b, 0x45, 0xfc], "mov eax, dword ptr [ebp-4h]"),
    (D, 0, &[0x8b, 0x81, 0x00, 0x00, 0x00, 0x80], "mov eax, dword ptr [ecx-80000000h]"),
    (D, 0, &[0x8b, 0x82, 0x34, 0x12, 0x00, 0x00], "mov eax, dword ptr [edx+1234h]"),
    (D, 0, &[0x8b, 0x05, 0xfc, 0xff, 0xff, 0xff], "mov eax, dword ptr [0fffffffch]"),
    (D, 0, &[0x8b, 0x04, 0x24], "mov eax, dword ptr [esp]"),
    (D, 0, &[0x8b, 0x04, 0x08], "mov eax, dword ptr [eax+ecx]"),
    (D, 0, &[0x64, 0x8b, 0x44, 0x8b, 0xf0], "mov eax, dword ptr fs:[ebx+ecx*4-10h]"),
    (D, 0, &[0x8b, 0x04, 0xfd, 0x10, 0x00, 0x00, 0x00], "mov eax, dword ptr [edi*8+10h]"),
    (D, 0, &[0x8b, 0x04, 0x61], "mov eax, dword ptr [ecx*2]"),
    (D, 0, &[0x8b, 0x44, 0x61, 0x04], "mov eax, dword ptr [ecx*2+4h]"),
    (W, 0, &[0x67, 0x8b, 0x03], "mov ax, word ptr [ebx]"),
    // Instructions whose memory operand has no size word.
    (W, 0, &[0x8d, 0x40, 0x02], "lea ax, [bx+si+2h]"),
    (D, 0, &[0x2e, 0x8d, 0x00], "lea eax, cs:[eax]"),
    (W, 0, &[0x62, 0x07], "bound ax, [bx]"),
    (W, 0, &[0x0f, 0x01, 0x07], "sgdt [bx]"),
    (W, 0, &[0x0f, 0x01, 0x0f], "sidt [bx]"),
    (D, 0, &[0x0f, 0x01, 0x10], "lgdt [eax]"),
    (W, 0, &[0x2e, 0x0f, 0x01, 0x1e, 0x00, 0x01], "lidt cs:[100h]"),
    // Protection.
    (W, 0, &[0x63, 0xc8], "arpl ax, cx"),
    (W, 0, &[0x0f, 0x00, 0xc0], "sldt ax"),
    (W, 0, &[0x0f, 0x00, 0x0f], "str word ptr [bx]"),
    (W, 0, &[0x0f, 0x00, 0xd0], "lldt ax"),
    (D, 0, &[0x0f, 0x00, 0xd8], "ltr ax"),
    (W, 0, &[0x0f, 0x00, 0xe0], "verr ax"),
    (W, 0, &[0x0f, 0x00, 0x2f], "verw word ptr [bx]"),
    (W, 0, &[0x0f, 0x01, 0xe0], "smsw ax"),
    (W, 0, &[0x0f, 0x01, 0xf0], "lmsw ax"),
    (D, 0, &[0x0f, 0x02, 0xc1], "lar eax, ecx"),
    (W, 0, &[0x0f, 0x03, 0x07], "lsl ax, word ptr [bx]"),
    (W, 0, &[0x0f, 0x06], "clts"),
    (W, 0, &[0x0f, 0x07], "loadall"),
    // Far pointers.
    (W, 0, &[0xc4, 0x07], "les ax, dword ptr [bx]"),
    (D, 0, &[0xc5, 0x00], "lds eax, fword ptr [eax]"),
    (W, 0, &[0x0f, 0xb2, 0x27], "lss sp, dword ptr [bx]"),
    (D, 0, &[0x0f, 0xb4, 0x00], "lfs eax, fword ptr [eax]"),
    (W, 0, &[0x0f, 0xb5, 0x07], "lgs ax, dword ptr [bx]"),
    (W, 0, &[0xea, 0x5b, 0xe0, 0x00, 0xf0], "jmp 0f000h:0e05bh"),
    (D, 0, &[0x9a, 0x00, 0x10, 0x00, 0x00, 0x08, 0x00], "call 8h:1000h"),
    (W, 0, &[0xff, 0x1f], "call far dword ptr [bx]"),
    (D, 0, &[0xff, 0x2b], "jmp far fword ptr [ebx]"),
    // Near transfers through an operand.
    (D, 0, &[0xff, 0xd0], "call eax"),
    (W, 0, &[0xff, 0x27], "jmp word ptr [bx]"),
    (D, 0, &[0xff, 0x34, 0x24], "push dword ptr [esp]"),
    (W, 0, &[0xc3], "ret"),
    (W, 0, &[0xc2, 0x04, 0x00], "ret 4h"),
    (W, 0, &[0xcb], "retf"),
    (D, 0, &[0xca, 0x08, 0x00], "retf 8h"),
    // Relative targets: forward, backward and through the wrap.
    (W, 0x100, &[0xeb, 0x10], "jmp 112h"),
    (W, 0x100, &[0xeb, 0xfe], "jmp 100h"),
    (W, 0xfffe, &[0xeb, 0x02], "jmp 2h"),
    (W, 0x0000, &[0xeb, 0x80], "jmp 0ff82h"),
    (W, 0x1_2000, &[0xeb, 0x00], "jmp 2002h"),
    (D, 0xfffe, &[0xeb, 0x02], "jmp 10002h"),
    (W, 0xfffe, &[0x66, 0xeb, 0x02], "o32 jmp 10003h"),
    (D, 0xfffe, &[0x66, 0xeb, 0x02], "o16 jmp 3h"),
    (D, 0, &[0xe9, 0xfb, 0xff, 0xff, 0xff], "jmp 0h"),
    (W, 0x200, &[0xe8, 0xfd, 0xfe], "call 100h"),
    (W, 0, &[0x70, 0x00], "jo 2h"),
    (W, 0, &[0x71, 0x00], "jno 2h"),
    (W, 0, &[0x72, 0x00], "jb 2h"),
    (W, 0, &[0x73, 0x00], "jae 2h"),
    (W, 0, &[0x74, 0x00], "je 2h"),
    (W, 0, &[0x75, 0x00], "jne 2h"),
    (W, 0, &[0x76, 0x00], "jbe 2h"),
    (W, 0, &[0x77, 0x00], "ja 2h"),
    (W, 0, &[0x78, 0x00], "js 2h"),
    (W, 0, &[0x79, 0x00], "jns 2h"),
    (W, 0, &[0x7a, 0x00], "jp 2h"),
    (W, 0, &[0x7b, 0x00], "jnp 2h"),
    (W, 0, &[0x7c, 0x00], "jl 2h"),
    (W, 0, &[0x7d, 0x00], "jge 2h"),
    (W, 0, &[0x7e, 0x00], "jle 2h"),
    (D, 0x10, &[0x7f, 0xf0], "jg 2h"),
    (D, 0x1000, &[0x0f, 0x84, 0x00, 0x01, 0x00, 0x00], "je 1106h"),
    (W, 0, &[0x0f, 0x85, 0xfc, 0xff], "jne 0h"),
    (W, 0x10, &[0xe0, 0xfe], "loopne 10h"),
    (W, 0x10, &[0xe1, 0xfe], "loope 10h"),
    (D, 0x10, &[0xe2, 0xfe], "loop 10h"),
    (W, 0x10, &[0x67, 0xe2, 0xfd], "loop 10h, ecx"),
    (D, 0x10, &[0x67, 0xe0, 0xfd], "loopne 10h, cx"),
    (W, 0x10, &[0xe3, 0x05], "jcxz 17h"),
    (D, 0x10, &[0xe3, 0x05], "jecxz 17h"),
    (W, 0x10, &[0x67, 0xe3, 0x05], "jecxz 18h"),
    (D, 0x10, &[0x67, 0xe3, 0x05], "jcxz 18h"),
    // Byte sets and bit operations.
    (W, 0, &[0x0f, 0x90, 0xc0], "seto al"),
    (W, 0, &[0x0f, 0x91, 0xc0], "setno al"),
    (W, 0, &[0x0f, 0x92, 0xc0], "setb al"),
    (W, 0, &[0x0f, 0x93, 0xc0], "setae al"),
    (W, 0, &[0x0f, 0x94, 0x07], "sete byte ptr [bx]"),
    (W, 0, &[0x0f, 0x95, 0xc0], "setne al"),
    (W, 0, &[0x0f, 0x96, 0xc0], "setbe al"),
    (W, 0, &[0x0f, 0x97, 0xc0], "seta al"),
    (W, 0, &[0x0f, 0x98, 0xc0], "sets al"),
    (W, 0, &[0x0f, 0x99, 0xc0], "setns al"),
    (W, 0, &[0x0f, 0x9a, 0xc0], "setp al"),
    (W, 0, &[0x0f, 0x9b, 0xc0], "setnp al"),
    (W, 0, &[0x0f, 0x9c, 0xc0], "setl al"),
    (W, 0, &[0x0f, 0x9d, 0xc0], "setge al"),
    (W, 0, &[0x0f, 0x9e, 0xc0], "setle al"),
    (D, 0, &[0x0f, 0x9f, 0xc7], "setg bh"),
    (W, 0, &[0x0f, 0xa3, 0xd8], "bt ax, bx"),
    (D, 0, &[0x0f, 0xab, 0x18], "bts dword ptr [eax], ebx"),
    (W, 0, &[0x0f, 0xb3, 0xd8], "btr ax, bx"),
    (W, 0, &[0x0f, 0xbb, 0xd8], "btc ax, bx"),
    (W, 0, &[0x0f, 0xba, 0xe0, 0x07], "bt ax, 7h"),
    (D, 0, &[0x0f, 0xba, 0x28, 0x1f], "bts dword ptr [eax], 1fh"),
    (W, 0, &[0x0f, 0xba, 0xf0, 0x01], "btr ax, 1h"),
    (W, 0, &[0x0f, 0xba, 0xf8, 0x01], "btc ax, 1h"),
    (D, 0, &[0x0f, 0xbc, 0xc1], "bsf eax, ecx"),
    (W, 0, &[0x0f, 0xbd, 0x07], "bsr ax, word ptr [bx]"),
    // Size variants.
    (W, 0, &[0x98], "cbw"),
    (D, 0, &[0x98], "cwde"),
    (W, 0, &[0x99], "cwd"),
    (D, 0, &[0x99], "cdq"),
    (W, 0, &[0xcf], "iret"),
    (D, 0, &[0xcf], "iretd"),
    // Strings.
    (W, 0, &[0x6c], "insb"),
    (W, 0, &[0x6d], "insw"),
    (D, 0, &[0x6d], "insd"),
    (W, 0, &[0x6e], "outsb"),
    (W, 0, &[0x6f], "outsw"),
    (D, 0, &[0xf3, 0x6f], "rep outsd"),
    (W, 0, &[0xa4], "movsb"),
    (W, 0, &[0xf3, 0xa5], "rep movsw"),
    (D, 0, &[0xa5], "movsd"),
    (W, 0, &[0x64, 0xa4], "fs movsb"),
    (W, 0, &[0xf3, 0x26, 0xa4], "rep es movsb"),
    (W, 0, &[0xf3, 0xa6], "repe cmpsb"),
    (W, 0, &[0xf2, 0xa7], "repne cmpsw"),
    (D, 0, &[0xa7], "cmpsd"),
    (W, 0, &[0xaa], "stosb"),
    (W, 0, &[0xab], "stosw"),
    (D, 0, &[0xf3, 0xab], "rep stosd"),
    (W, 0, &[0xf3, 0xac], "rep lodsb"),
    (W, 0, &[0xad], "lodsw"),
    (D, 0, &[0xad], "lodsd"),
    (W, 0, &[0xf2, 0xae], "repne scasb"),
    (W, 0, &[0xf3, 0xaf], "repe scasw"),
    (D, 0, &[0xaf], "scasd"),
    (W, 0, &[0xf2, 0xa4], "repne movsb"),
    // Ports, flags, interrupts.
    (W, 0, &[0xe4, 0x60], "in al, 60h"),
    (D, 0, &[0xe5, 0xf0], "in eax, 0f0h"),
    (W, 0, &[0xe6, 0x20], "out 20h, al"),
    (W, 0, &[0xe7, 0x20], "out 20h, ax"),
    (W, 0, &[0xec], "in al, dx"),
    (D, 0, &[0xed], "in eax, dx"),
    (W, 0, &[0xee], "out dx, al"),
    (D, 0, &[0xef], "out dx, eax"),
    (W, 0, &[0x9b], "wait"),
    (W, 0, &[0x9e], "sahf"),
    (W, 0, &[0x9f], "lahf"),
    (W, 0, &[0xcc], "int3"),
    (W, 0, &[0xcd, 0x21], "int 21h"),
    (W, 0, &[0xce], "into"),
    (W, 0, &[0xd6], "salc"),
    (W, 0, &[0xd7], "xlatb"),
    (W, 0, &[0x36, 0xd7], "ss xlatb"),
    // Sizes that only the prefix shows.
    (D, 0, &[0x67, 0xd7], "a16 xlatb"),
    (W, 0, &[0x67, 0xd7], "a32 xlatb"),
    (D, 0, &[0x67, 0xf3, 0xa4], "rep a16 movsb"),
    (W, 0, &[0x67, 0x64, 0x6e], "fs a32 outsb"),
    (W, 0, &[0x67, 0xf2, 0xaf], "repne a32 scasw"),
    (W, 0, &[0x67, 0x66, 0xab], "a32 stosd"),
    (D, 0, &[0x67, 0x90], "nop"),
    (W, 0, &[0x66, 0xc3], "o32 ret"),
    (D, 0, &[0x66, 0xc2, 0x04, 0x00], "o16 ret 4h"),
    (W, 0, &[0x66, 0xcb], "o32 retf"),
    (W, 0, &[0x66, 0xc9], "o32 leave"),
    (W, 0, &[0x66, 0xc8, 0x08, 0x00, 0x00], "o32 enter 8h, 0h"),
    (W, 0, &[0x66, 0x6a, 0x01], "o32 push 1h"),
    (W, 0, &[0x66, 0x68, 0x01, 0x00, 0x00, 0x00], "o32 push 1h"),
    (W, 0, &[0x66, 0x06], "o32 push es"),
    (D, 0, &[0x66, 0x0f, 0xa9], "o16 pop gs"),
    (W, 0, &[0x66, 0xe8, 0x0a, 0x00, 0x00, 0x00], "o32 call 10h"),
    (D, 0, &[0x66, 0x74, 0x02], "o16 je 5h"),
    (W, 0, &[0x66, 0x0f, 0x84, 0x00, 0x00, 0x00, 0x00], "o32 je 7h"),
    (W, 0, &[0x66, 0xea, 0x34, 0x12, 0x00, 0x00, 0x00, 0x10], "o32 jmp 1000h:1234h"),
    (D, 0, &[0x66, 0x0f, 0x01, 0x10], "o16 lgdt [eax]"),
    (D, 0, &[0x66, 0x0f, 0x01, 0x18], "o16 lidt [eax]"),
    (D, 0, &[0x66, 0x0f, 0x01, 0x00], "sgdt [eax]"),
    // EBP as an index alone uses DS.
    (D, 0, &[0x8b, 0x04, 0x2d, 0x00, 0x00, 0x00, 0x00], "mov eax, dword ptr [ebp*1]"),
    (D, 0, &[0x8b, 0x04, 0x0d, 0x00, 0x00, 0x00, 0x00], "mov eax, dword ptr [ecx]"),
    (W, 0, &[0xf1], "icebp"),
    (W, 0, &[0xf4], "hlt"),
    (W, 0, &[0xf5], "cmc"),
    (W, 0, &[0xf8], "clc"),
    (W, 0, &[0xf9], "stc"),
    (W, 0, &[0xfa], "cli"),
    (W, 0, &[0xfb], "sti"),
    (W, 0, &[0xfc], "cld"),
    (W, 0, &[0xfd], "std"),
    // Coprocessor escapes.
    (W, 0, &[0xd9, 0xd0], "esc 0ah, ax"),
    (D, 0, &[0xdb, 0xe3], "esc 1ch, ebx"),
    (W, 0, &[0xdb, 0x17], "esc 1ah, [bx]"),
    (D, 0, &[0x65, 0xdf, 0x38], "esc 3fh, gs:[eax]"),
    // Prefixes.
    (W, 0, &[0xf0, 0x01, 0x07], "lock add word ptr [bx], ax"),
    (W, 0, &[0xf0, 0x26, 0xfe, 0x07], "lock inc byte ptr es:[bx]"),
    (W, 0, &[0xf3, 0x90], "repe nop"),
    (W, 0, &[0xf2, 0xc3], "repne ret"),
    (W, 0, &[0x2e, 0x90], "cs nop"),
    (W, 0, &[0x3e, 0x01, 0xc0], "ds add ax, ax"),
    (W, 0, &[0x26, 0x36, 0x8b, 0x07], "mov ax, word ptr ss:[bx]"),
    (W, 0, &[0x67, 0x90], "nop"),
    (W, 0, &[0x66, 0xf4], "hlt"),
    // Data.
    (W, 0, &[0x0f, 0x0b], "db 0fh"),
    (W, 0, &[0x8d, 0xc0], "db 8dh"),
    (W, 0, &[0xf0, 0x90], "db 0f0h"),
    (D, 0, &[0xff, 0xff], "db 0ffh"),
    (
        W,
        0,
        &[0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66],
        "db 66h",
    ),
];

#[test]
fn hand_written_encodings() {
    for &(big, offset, bytes, text) in CASES {
        let line = disassemble(bytes, offset, big).unwrap();
        assert_eq!(line.to_string(), text, "{bytes:02x?}");
        let length = if text.starts_with("db ") {
            1
        } else {
            bytes.len()
        };
        assert_eq!(usize::from(line.length()), length, "{bytes:02x?}");
    }
}

#[test]
fn every_mnemonic_has_an_encoding() {
    for name in Mnemonic::ALL {
        let name = name.text();
        assert!(
            CASES
                .iter()
                .any(|case| case.3.split(' ').any(|word| word == name)),
            "{name}"
        );
    }
}

#[test]
fn a_cut_instruction_gives_no_line() {
    for &(big, offset, bytes, text) in CASES {
        if text.starts_with("db ") {
            continue;
        }
        for length in 0..bytes.len() {
            assert!(
                disassemble(&bytes[..length], offset, big).is_none(),
                "{text}"
            );
        }
    }
}

#[test]
fn bytes_after_the_instruction_are_ignored() {
    let line = disassemble(&[0x40, 0xff, 0xff], 0, false).unwrap();
    assert_eq!((line.length(), line.to_string()), (1, "inc ax".to_string()));
}

/// Both maps, every `ModRM` byte, both code sizes, with and without the size
/// prefixes: the line agrees with the decoder.
#[test]
fn every_encoding_agrees_with_the_decoder() {
    let mut text = String::new();
    for two in [false, true] {
        for opcode in 0..=255u8 {
            for modrm in 0..=255u8 {
                for variant in 0..8u8 {
                    let big = variant & 1 != 0;
                    let prefixes: &[u8] = match variant >> 1 {
                        0 => &[],
                        1 => &[0x66],
                        2 => &[0x67],
                        _ => &[0x66, 0x67],
                    };
                    let head: &[u8] = if two {
                        &[0x0f, opcode, modrm]
                    } else {
                        &[opcode, modrm]
                    };
                    let mut bytes = [0x25; 20];
                    bytes[..prefixes.len()].copy_from_slice(prefixes);
                    bytes[prefixes.len()..][..head.len()].copy_from_slice(head);

                    let decoded = decode(&mut Slice(&bytes), big);
                    let line = disassemble(&bytes, 0x1234, big).unwrap();
                    text.clear();
                    write!(text, "{line}").unwrap();
                    assert!(!text.is_empty());
                    let data = text.starts_with("db ");
                    match decoded {
                        Ok(i) => assert!(!data && line.length() == i.length, "{bytes:02x?} {text}"),
                        Err(_) => {
                            assert!(data && line.length() == 1, "{bytes:02x?} {text}");
                        }
                    }
                }
            }
        }
    }
}
