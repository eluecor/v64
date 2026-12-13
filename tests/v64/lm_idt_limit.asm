; Prueba del limite de la IDT en Long Mode (sector de arranque de 512 bytes).
; La IDT tiene limite 14*16-1 (vectores 0..13). Justo despues, fuera del limite,
; hay una puerta valida para el vector 0x20 que apunta a un manejador de FALLO.
; `int 0x20` debe producir #GP con codigo de error 0x20*8+2 = 0x102 en lugar de
; usar esa puerta. Resultado por COM1: "IDT PASS" o "IDT FAIL".
bits 16
org 0x7C00

IDT     equ 0x5000

start:
    cli
    xor ax, ax
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov sp, 0x7C00

    mov di, 0x1000                      ; tablas de paginas + IDT a cero
    mov cx, 0x5000 / 2
    rep stosw
    mov dword [0x1000], 0x2003
    mov dword [0x2000], 0x3003
    mov dword [0x3000], 0x0083

    lgdt [gdt_desc]
    mov eax, cr4
    or eax, 1 << 5
    mov cr4, eax
    mov eax, 0x1000
    mov cr3, eax
    mov ecx, 0xC0000080
    rdmsr
    or eax, 1 << 8
    wrmsr
    mov eax, cr0
    or eax, (1 << 31) | 1
    mov cr0, eax
    jmp 0x08:long_mode

bits 64
long_mode:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov rsp, 0x90000

    mov eax, 13                         ; #GP -> gp_handler (dentro del limite)
    lea rbx, [rel gp_handler]
    call set_gate
    mov eax, 0x20                       ; vector 0x20 -> fail_handler (fuera del limite)
    lea rbx, [rel fail_handler]
    call set_gate
    lidt [rel idt_desc]

    int 0x20
    lea rsi, [rel msg_fail]             ; no deberia volver aqui
    jmp finish

gp_handler:
    pop rax                             ; codigo de error
    lea rsi, [rel msg_pass]
    lea rdx, [rel msg_fail]
    cmp rax, 0x102
    cmovne rsi, rdx
    jmp finish

fail_handler:
    lea rsi, [rel msg_fail]

finish:
    mov dx, 0x3F8
.l: lodsb
    test al, al
    jz .h
    out dx, al
    jmp .l
.h: hlt
    jmp .h

set_gate:                               ; eax = vector, rbx = manejador
    shl eax, 4
    lea rdi, [IDT + rax]
    mov [rdi], bx                       ; offset 15..0
    mov word [rdi + 2], 0x08            ; selector
    mov word [rdi + 4], 0x8E00          ; IST 0, puerta de interrupcion, P=1, DPL=0
    shr rbx, 16
    mov [rdi + 6], bx                   ; offset 31..16
    shr rbx, 16
    mov [rdi + 8], ebx                  ; offset 63..32
    ret

align 8
gdt:
    dq 0
    dq 0x00AF9A000000FFFF
    dq 0x00CF92000000FFFF
gdt_desc:
    dw gdt_desc - gdt - 1
    dd gdt
idt_desc:
    dw 14 * 16 - 1
    dq IDT

msg_pass: db "IDT PASS", 10, 0
msg_fail: db "IDT FAIL", 10, 0

times 510 - ($ - $$) db 0
dw 0xAA55
