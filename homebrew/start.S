/* The eapp header and import chain. The file is mapped whole at 0x18000000. */
    .syntax unified
    .arm
    .section .header, "a"
    .ascii "eapp"
    .word 0x10001000, 5, 0x28
    .word imports
    .word eapp_entry
    .word 0, 0, 0
    .word eapp_frame
imports:
    .ascii "InputEvents"
    .zero 0x20 - 11
    .zero 0x10
    .word 1
    .word audio
input_stub:
    ldr pc, [pc, #-4]
    .word 0
audio:                              /* numbered services: a jump each, then a slot each */
    .ascii "Audio"
    .zero 0x20 - 5
    .zero 0x10
    .word 17
    .word files
audio_stub:
    .rept 17
    ldr pc, [pc, #(17 * 4 - 8)]
    .endr
    .zero 17 * 4
files:
    .ascii "AsyncFileIO"
    .zero 0x20 - 11
    .zero 0x10
    .word 5
    .word sentinel
files_stub:
    .rept 5
    ldr pc, [pc, #(5 * 4 - 8)]
    .endr
    .zero 5 * 4
sentinel:
    .ascii "$$$$ a^n + b^n = c^n | n>2 $$$$"
    .zero 0x40 - 31
    .text
    .globl input_poll
input_poll:                         /* the host looks at r4 and r5: give it nothing */
    push {r4, r5, r6, lr}
    mov r4, #0
    mov r5, #0
    bl input_stub
    pop {r4, r5, r6, pc}

    .globl audio_stop, audio_repeat, audio_new, audio_play, audio_data, audio_bytes, audio_rate, audio_channels, audio_bits
audio_stop: b audio_stub + 5 * 4
audio_repeat: b audio_stub + 16 * 4 /* plays, 0 for ever */
audio_new: b audio_stub             /* (1, slot, 0, 0): a source */
audio_play: b audio_stub + 2 * 4
audio_data: b audio_stub + 7 * 4
audio_bytes: b audio_stub + 8 * 4
audio_rate: b audio_stub + 10 * 4
audio_channels: b audio_stub + 11 * 4
audio_bits: b audio_stub + 12 * 4

    .globl file_open, file_store
file_open: b files_stub + 3 * 4     /* (1, name, request): a saved file, read into the request's buffer */
file_store: b files_stub + 4 * 4    /* (1, name, request), operation 7: the buffer becomes the file */

    .globl copy_screen
copy_screen:                        /* (to, from): 320x240 of 16 bits, eight words at a time */
    push {r4-r10, lr}
    mov r2, #4800
1:  ldmia r1!, {r3-r10}
    stmia r0!, {r3-r10}
    subs r2, r2, #1
    bne 1b
    pop {r4-r10, pc}
    .globl show_screen
show_screen:                        /* (to, from): the same, the bottom row first, as the display keeps it */
    push {r4-r10, lr}
    add r1, r1, #0x25800
    mov r2, #240
2:  sub r1, r1, #640
    mov r12, #20
3:  ldmia r1!, {r3-r10}
    stmia r0!, {r3-r10}
    subs r12, r12, #1
    bne 3b
    sub r1, r1, #640
    subs r2, r2, #1
    bne 2b
    pop {r4-r10, pc}

    .weak __aeabi_lmul
__aeabi_lmul:                       /* 64-bit multiply, for Thumb code */
    push {r4, lr}
    umull r4, lr, r0, r2
    mla lr, r0, r3, lr
    mla r1, r2, r1, lr
    mov r0, r4
    pop {r4, lr}
    bx lr
