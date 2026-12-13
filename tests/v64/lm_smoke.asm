; Prueba de humo de Long Mode para v64: sector de arranque de 512 bytes.
; Modo real -> paginacion de 4 niveles (identidad, 2 MB) -> 64 bits.
; Escribe por COM1 (0x3F8) y en VGA texto (0xB8000).
bits 16
org 0x7C00

start:
    cli
    xor ax, ax
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov sp, 0x7C00

    mov si, msg_rm
    call serial_str16

    ; CPUID: comprobar soporte de Long Mode
    mov eax, 0x80000001
    cpuid
    test edx, 1 << 29
    jz no_lm

    ; Tablas de paginas en 0x1000 (PML4), 0x2000 (PDPT), 0x3000 (PD)
    mov di, 0x1000
    mov cx, 0x3000 / 2
    xor ax, ax
    rep stosw
    mov dword [0x1000], 0x2003
    mov dword [0x2000], 0x3003
    mov dword [0x3000], 0x0083          ; pagina de 2 MB, presente + RW

    lgdt [gdt_desc]

    mov eax, cr4
    or eax, 1 << 5                      ; PAE
    mov cr4, eax
    mov eax, 0x1000
    mov cr3, eax
    mov ecx, 0xC0000080                 ; EFER
    rdmsr
    or eax, 1 << 8                      ; LME
    wrmsr
    mov eax, cr0
    or eax, (1 << 31) | 1               ; PG | PE
    mov cr0, eax
    jmp 0x08:long_mode

no_lm:
    mov si, msg_nolm
    call serial_str16
.h: hlt
    jmp .h

serial_str16:
    lodsb
    test al, al
    jz .d
    mov dx, 0x3F8
    out dx, al
    jmp serial_str16
.d: ret

bits 64
long_mode:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov rsp, 0x90000

    lea rsi, [rel msg_lm]
    call serial_str64

    ; Aritmetica de 64 bits: 0x123456789 * 0x10 + R8..R15
    mov rax, 0x0000000123456789
    mov rbx, 0x10
    mul rbx                             ; rax = 0x1234567890
    mov r15, 0x0F00000000000000
    add rax, r15                        ; 0x0F00001234567890
    call serial_hex64

    ; Comprobacion: se esperaba 0F00001234567890
    mov rbx, 0x0F00001234567890
    cmp rax, rbx
    lea rsi, [rel msg_ok]
    lea rdx, [rel msg_bad]
    cmovne rsi, rdx
    call serial_str64

    ; Mensaje en pantalla VGA
    lea rsi, [rel msg_vga]
    mov rdi, 0xB8000
.v: lodsb
    test al, al
    jz .done
    mov ah, 0x2F
    stosw
    jmp .v
.done:
    hlt
    jmp .done

serial_str64:
    lodsb
    test al, al
    jz .d
    mov dx, 0x3F8
    out dx, al
    jmp serial_str64
.d: ret

serial_hex64:                           ; imprime RAX en hex
    push rax
    mov rcx, 16
.l: rol rax, 4
    mov rdx, rax
    and dl, 0x0F
    add dl, '0'
    cmp dl, '9'
    jbe .p
    add dl, 7
.p: push rax
    mov al, dl
    mov dx, 0x3F8
    out dx, al
    pop rax
    loop .l
    mov al, 10
    mov dx, 0x3F8
    out dx, al
    pop rax
    ret

align 8
gdt:
    dq 0
    dq 0x00AF9A000000FFFF               ; codigo 64 bits
    dq 0x00CF92000000FFFF               ; datos
gdt_desc:
    dw gdt_desc - gdt - 1
    dd gdt

msg_rm:   db "V64TEST: modo real", 10, 0
msg_nolm: db "V64TEST: CPUID sin Long Mode", 10, 0
msg_lm:   db "V64TEST: en Long Mode", 10, "V64TEST: rax=", 0
msg_ok:   db "V64TEST: PASS", 10, 0
msg_bad:  db "V64TEST: FAIL", 10, 0
msg_vga:  db " v64: LONG MODE OK ", 0

times 510 - ($ - $$) db 0
dw 0xAA55
