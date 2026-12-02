# VEX: AVX, AVX2, FMA, F16C, BMI1/2, AVX-VNNI, AVX-IFMA, AVX-NE-CONVERT,
# AVX-VNNI-INT8/16, SHA512, SM3, SM4, CMPccXADD, AMX, VAES, VPCLMULQDQ.
        .text
avx:
        vmovups (%rax), %ymm0
        vmovaps %ymm15, (%r8)
        vaddps  %ymm1, %ymm2, %ymm3
        vaddsd  (%rax), %xmm2, %xmm3
        vmovss  (%r9,%r10,4), %xmm11
        vzeroupper
        vzeroall
        vpshufd $0x1b, %ymm1, %ymm2
        vpsrlq  $3, %ymm2, %ymm3
        vpslldq $3, %xmm2, %xmm3
        vcmpps  $0x1f, %ymm1, %ymm2, %ymm3
        vpinsrw $1, %eax, %xmm1, %xmm2
        vpextrw $1, %xmm1, %eax
        vshufps $1, %ymm1, %ymm2, %ymm3
        vpermq  $0x4e, %ymm1, %ymm2
        vperm2i128 $0x31, %ymm1, %ymm2, %ymm3
        vinserti128 $1, %xmm1, %ymm2, %ymm3
        vextracti128 $1, %ymm1, (%rax)
        vpblendd $5, %ymm1, %ymm2, %ymm3
        vblendvps %ymm4, %ymm1, %ymm2, %ymm3
        vpgatherdd %ymm1, (%rax,%ymm2,4), %ymm3
        vgatherqpd %ymm1, 8(%rax,%ymm2,8), %ymm3
        vpbroadcastb %xmm1, %ymm2
        vbroadcastss (%rax), %ymm1
        vpmaskmovd (%rax), %ymm1, %ymm2
        vtestps %ymm1, %ymm2
        vfmadd231ps %ymm1, %ymm2, %ymm3
        vfnmsub132sd (%rax), %xmm2, %xmm3
        vcvtph2ps %xmm1, %ymm2
        vcvtps2ph $1, %ymm1, %xmm2
        andnq   %rax, %rbx, %rcx
        bextrl  %eax, (%rbx), %ecx
        blsrq   %rax, %rbx
        blsmskl %eax, %ebx
        blsil   (%rax), %ebx
        bzhiq   %rax, %rbx, %rcx
        pdepq   %rax, %rbx, %rcx
        pextl   %eax, %ebx, %ecx
        mulxq   %rax, %rbx, %rcx
        rorxq   $5, %rax, %rbx
        sarxl   %eax, %ebx, %ecx
        shlxq   %rax, (%rbx), %rcx
        shrxl   %eax, %ebx, %ecx
        {vex} vpdpbusd %ymm1, %ymm2, %ymm3
        {vex} vpmadd52luq %ymm1, %ymm2, %ymm3
        vbcstnebf162ps (%rax), %ymm1
        vcvtneps2bf16 %ymm1, %xmm2
        vpdpbssd %ymm1, %ymm2, %ymm3
        vpdpwsud %ymm1, %ymm2, %ymm3
        vsha512msg1 %xmm1, %ymm2
        vsha512rnds2 %xmm1, %ymm2, %ymm3
        vsm3msg1 %xmm1, %xmm2, %xmm3
        vsm3rnds2 $1, %xmm1, %xmm2, %xmm3
        vsm4key4 %ymm1, %ymm2, %ymm3
        cmpbexadd %eax, %ebx, (%rcx)
        cmpoxadd %rax, %rbx, (%rcx)
        ldtilecfg (%rax)
        sttilecfg (%rax)
        tilerelease
        tilezero %tmm1
        tileloadd (%rax,%rbx,4), %tmm2
        tileloaddt1 (%rax,%rbx,4), %tmm2
        tilestored %tmm2, (%rax,%rbx,4)
        tdpbssd %tmm1, %tmm2, %tmm3
        tdpbf16ps %tmm1, %tmm2, %tmm3
        tdpfp16ps %tmm1, %tmm2, %tmm3
        tcmmimfp16ps %tmm1, %tmm2, %tmm3
        vaesenc %ymm1, %ymm2, %ymm3
        vpclmulqdq $1, %ymm1, %ymm2, %ymm3
        {vex3} vaddps %xmm1, %xmm2, %xmm3
        vaddps  %xmm8, %xmm9, %xmm10
        vldmxcsr (%rax)
        kmovw   %k1, %k2
        kandw   %k1, %k2, %k3
        kortestw %k1, %k2
        kshiftlw $3, %k1, %k2
        kunpckbw %k1, %k2, %k3
        kaddq   %k1, %k2, %k3
        vmovdqu (%rip), %ymm0
