# Legacy-encoded corner cases: immediates, moffs, groups, prefixes.
        .text
legacy:
        movabs  0x1122334455667788, %al
        movabs  0x1122334455667788, %rax
        movabs  %eax, 0x1122334455667788
        movabs  %ax, 0x1122334455667788
        addr32 movl 0x11223344, %eax
        movabsq $0x1122334455667788, %r11
        movl    $0x11223344, %r11d
        movw    $0x1122, %r11w
        movq    $-1, %rax
        movw    $0x1234, (%rax)
        movl    $0x12345678, 0x10(%rax,%rbx,4)
        addw    $0x1234, %ax
        addw    $0x1234, %bx
        addq    $0x12345678, %rax
        pushw   $0x1234
        pushq   $0x12345678
        pushq   $1
        imulw   $0x1234, %ax, %bx
        imulq   $0x12345678, (%rsp), %rbx
        imul    $3, %rcx, %rdx
        testb   $1, (%rax)
        testw   $0x1234, (%rax)
        testl   $0x12345678, 8(%rax)
        testq   $0x12345678, %rax
        notl    (%rax)
        negq    8(%rax)
        mulb    %cl
        divl    (%rax,%rbx)
        idivq   %rcx
        .byte 0xf6, 0xc8, 0x11            # test /1 (undocumented alias)
        .byte 0xf7, 0x48, 0x08, 1, 2, 3, 4
        enter   $0x1234, $5
        enter   $0, $0
        leave
        ret     $16
        ret
        lret    $8
        lret
        iretq
        int3
        int     $3
        int     $0x80
        .byte 0xf1                      # int1
        hlt
        ud2
        ud1     (%rax), %eax
        .byte 0x0f, 0xff, 0x00          # ud0 (%rax), %eax
        syscall
        sysretq
        sysret
        sysenter
        sysexit
        cpuid
        rdtsc
        rdtscp
        xlat
        cwtl
        cltq
        cqto
        sahf
        lahf
        pushfq
        popfq
        pushw   %fs
        pushq   %fs
        popq    %gs
        inb     $0x80, %al
        outl    %eax, $0x80
        inw     %dx, %ax
        rep movsb
        rep movsq
        repne scasb
        repe cmpsw
        rep stosl
        rep lodsq
        rep insb
        rep outsw
        lock addl $1, (%rax)
        lock xaddq %rax, (%rbx)
        lock cmpxchg16b (%rdi)
        lock cmpxchg8b 8(%rdi)
        lock btsq $3, (%rax)
        lock incl (%rax)
        xchg    %rax, (%rbx)
        xchg    %r8, %rax
        nop
        pause
        nopw    0x0(%rax,%rax,1)
        nopl    0x0(%rax)
        .byte 0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0
        .byte 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0
        endbr64
        endbr32
        notrack jmp *%rax
        notrack call *(%rbx)
        .byte 0xf2, 0xff, 0xe1          # bnd jmp *%rcx
        .byte 0xf2, 0xc3                # bnd ret
        shlq    $3, %rax
        shrl    %cl, (%rax)
        rolw    (%rax)
        rclq    $1, %rax
        .byte 0xc1, 0x30, 5             # sal /6 alias
        shldq   $5, %rax, (%rbx)
        shrdl   %cl, %ecx, %edx
        btl     $5, %eax
        btcq    %rax, (%rbx)
        bswap   %r12
        movzbl  (%rax), %eax
        movswq  %ax, %rax
        movslq  (%rax), %rax
        cmovneq (%rax), %rbx
        sete    (%rax)
        popcntq %rax, %rbx
        lzcntl  (%rax), %eax
        tzcntw  %ax, %bx
        crc32b  %al, %ebx
        crc32q  (%rax), %rbx
        movbe   (%rax), %ecx
        adcxq   %rax, %rbx
        adoxl   (%rax), %ecx
        rdrand  %eax
        rdseed  %rax
        rdpid   %rax
        rdfsbase %rax
        wrgsbase %r11
        lfence
        mfence
        sfence
        clflush (%rax)
        clflushopt (%rax)
        clwb    (%rax)
        prefetcht0 (%rax)
        prefetchw (%rax)
        prefetchnta 0x40(%rax)
        fxsave  (%rax)
        xsave64 (%rax)
        xrstors (%rax)
        xsavec  (%rax)
        ldmxcsr (%rax)
        lgdt    (%rax)
        sgdt    (%rax)
        lidt    (%rax)
        invlpg  (%rax)
        swapgs
        monitor
        mwait
        clac
        stac
        xgetbv
        xsetbv
        vmcall
        vmlaunch
        vmresume
        vmxoff
        vmrun
        vmmcall
        vmload
        vmsave
        stgi
        clgi
        skinit
        invlpga
        monitorx
        mwaitx
        clzero
        rdpru
        wrpkru
        rdpkru
        serialize
        lldt    %ax
        ltr     %ax
        str     %eax
        sldt    (%rax)
        verr    %ax
        verw    (%rax)
        larl    %eax, %ebx
        lslq    (%rax), %rbx
        smsw    %eax
        lmsw    %ax
        movq    %cr0, %rax
        movq    %rax, %cr3
        movq    %cr8, %rax
        movq    %dr7, %rax
        movq    %rax, %dr0
        invd
        wbinvd
        clts
        rdmsr
        wrmsr
        rdpmc
        rsm
        invpcid (%rax), %rax
        invept  (%rax), %rax
        invvpid (%rax), %rax
        vmptrld (%rax)
        vmptrst (%rax)
        vmclear (%rax)
        vmxon   (%rax)
        vmreadq %rax, %rbx
        vmwriteq %rax, %rbx
        movdiri %rax, (%rbx)
        movdir64b (%rax), %rbx
        enqcmd  (%rax), %rbx
        enqcmds (%rax), %rbx
        wrssq   %rax, (%rbx)
        wrussq  %rax, (%rbx)
        incsspq %rax
        rdsspq  %rax
        saveprevssp
        rstorssp (%rax)
        setssbsy
        clrssbsy (%rax)
        ptwrite %rax
        umonitor %rax
        umwait  %eax
        tpause  %eax
        cldemote (%rax)
        tdcall
        seamcall
        seamret
        pconfig
        encls
        enclu
        enclv
        wbnoinvd
        uiret
        clui
        stui
        testui
        senduipi %rax
        hreset  $1
        xbegin  1f
        xend
        xabort  $0x55
        xtest
        xacquire lock incl (%rax)
        xrelease movl $0, (%rax)
1:      jmp     1b
        jmp     2f
        .fill   200, 1, 0x90
2:      je      1b
        jne     3f
        .fill   300, 1, 0x90
3:      loop    3b
        loope   3b
        loopne  3b
        jrcxz   3b
        jecxz   3b
        call    3b
        call    *%rax
        call    *%r11
        call    *(%rax)
        call    *0x10(%rax,%rbx,8)
        call    *0x10(%rip)
        call    *%fs:0x10
        call    *0x1000
        jmp     *(%r12)
        jmp     *(%r13)
        jmp     *0x8(,%r14,8)
        jmp     *(%rsp)
        lcall   *(%rax)
        ljmp    *(%rax)
        rex64 lcall *(%rax)
        movq    %fs:0x28, %rax
        movq    %gs:(%rax), %rax
        leaq    0x10(%rip), %rax
        .byte 0x67, 0x48, 0x8d, 0x05, 0x10, 0, 0, 0   # addr32 lea 0x10(%eip), %rax
        movl    0x12345678(,%rax,2), %eax
        movl    (%r12,%r13,1), %eax
        movl    (%rbp), %eax
        movl    (%r13), %eax
        movl    -8(%rsp), %eax
        addr32 movl (%eax,%ebx,4), %ecx
        fldl    (%rax)
        fstps   8(%rax)
        faddp   %st, %st(1)
        fnstsw  %ax
        fninit
        fxch    %st(3)
        fldz
        fcomip  %st(1), %st
        fisttpll (%rax)
        frstor  (%rax)
        emms
        femms
        movq    %mm0, %mm1
        paddb   %mm1, %mm2
        psrlq   $3, %mm0
        pshufw  $0x1b, %mm0, %mm1
        maskmovq %mm0, %mm1
