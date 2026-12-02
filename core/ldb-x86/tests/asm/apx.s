# APX: REX2, EVEX-promoted legacy (map 4), NDD, NF, CCMP/CTEST, CFCMOV,
# PUSH2/POP2, PUSHP/POPP, JMPABS, extended GPRs in VEX/EVEX memory operands.
        .text
apx:
        movq    %r16, %r17
        addq    (%r31), %r30
        movl    $0x12345678, %r20d
        movabsq $0x1122334455667788, %r16
        leaq    0x10(%r16,%r17,4), %r18
        call    *%r16
        call    *(%r17)
        jmp     *0x8(%r18,%r19,8)
        pushq   %r16
        popq    %r31
        pushp   %rax
        popp    %r16
        push2   %rax, %rbx
        pop2    %r16, %r17
        push2p  %rax, %r17
        jmpabs  $0x1122334455667788
        addq    %rax, %rbx, %rcx
        addl    $0x12345678, %eax, %ebx
        addw    $0x1234, %ax, %bx
        subq    $1, (%rax), %rbx
        {nf} addq %rax, %rbx
        {nf} imulq $0x12345678, %rax, %rbx
        imulq   %rax, %rbx, %rcx
        {evex} imulq $3, %rax, %rbx
        shlq    $3, %rax, %rbx
        shrdq   $3, %rax, %rbx, %rcx
        shldq   %cl, %rax, %rbx, %rcx
        negq    %rax, %rbx
        notq    (%rax), %rbx
        incq    %rax, %rbx
        {nf} decq %rax
        ccmpzq  {dfv=of} %rax, %rbx
        ccmpneq {dfv=cf} $0x12345678, %rax
        ccmpbl  {dfv=} $1, (%rax)
        ctesteb {dfv=sf} $0x12, %al
        ctestnel {dfv=} $0x12345678, (%rax)
        ctestaq {dfv=zf} %rax, %rbx
        cfcmovneq %rax, %rbx
        cfcmovel (%rax), %ebx
        cmovneq %rax, %rbx, %rcx
        setzue  %al
        {nf} tzcntq %rax, %rbx
        {evex} popcntq %rax, %rbx
        {evex} crc32q %rax, %rbx
        {evex} movbeq %rax, (%rbx)
        {evex} adcxq %rax, %rbx
        adoxq   %rax, %rbx, %rcx
        {evex} invpcid (%rax), %rax
        {evex} movdiri %rax, (%rbx)
        {evex} movdir64b (%r16), %r17
        {evex} enqcmd (%rax), %rbx
        {evex} wrssq %rax, (%rbx)
        {evex} kmovq %k1, %rax
        andnq   %r16, %r17, %r18
        bzhiq   %r16, %r17, %r18
        rorxq   $5, %r16, %r17
        vmovdqu64 (%r16,%r17,8), %zmm0
        vaddps  0x40(%r31), %zmm1, %zmm2
        vpgatherdd (%r20,%zmm1,4), %zmm2{%k1}
        {evex} ldtilecfg (%r16)
        {evex} tileloadd (%r16,%r17,1), %tmm1
        urdmsr  %rax, %rbx
        urdmsr  $0x12345678, %rax
        uwrmsr  %rax, %rbx
        uwrmsr  %rax, $0x12345678
        urdmsr  $0x12345678, %r16
        cmpbexadd %r16d, %r17d, (%r18)
