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
    .word sentinel
input_stub:
    ldr pc, [pc, #-4]
    .word 0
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

    .weak __aeabi_lmul
__aeabi_lmul:                       /* 64-bit multiply, for Thumb code */
    push {r4, lr}
    umull r4, lr, r0, r2
    mla lr, r0, r3, lr
    mla r1, r2, r1, lr
    mov r0, r4
    pop {r4, lr}
    bx lr
