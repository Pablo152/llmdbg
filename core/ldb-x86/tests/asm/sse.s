# SSE through SSE4.2, AES, SHA, GFNI, SSE4a, 3DNow!.
        .text
sse:
        movups  (%rax), %xmm0
        movupd  %xmm1, (%rax)
        movss   (%rax), %xmm8
        movsd   %xmm15, 8(%rax)
        movhlps %xmm1, %xmm2
        unpcklps %xmm1, %xmm2
        cvtsi2sdq %rax, %xmm1
        cvttsd2si %xmm1, %eax
        ucomiss %xmm1, %xmm2
        comisd  (%rax), %xmm3
        sqrtps  %xmm1, %xmm2
        andnpd  %xmm1, %xmm2
        cmpltps %xmm1, %xmm2
        cmpps   $7, (%rax), %xmm2
        shufps  $0x44, %xmm1, %xmm2
        pinsrw  $3, %eax, %xmm1
        pextrw  $3, %xmm1, %eax
        pshufd  $0x1b, %xmm0, %xmm1
        pshuflw $0x1b, %xmm0, %xmm1
        pshufhw $0x1b, (%rax), %xmm1
        psrldq  $4, %xmm1
        pslldq  $4, %xmm1
        psrlw   $3, %xmm2
        psraw   $3, %xmm2
        movdqa  (%rax), %xmm1
        movdqu  %xmm1, (%rax)
        movq    %xmm0, %rax
        movd    %eax, %xmm0
        movq    (%rax), %xmm0
        movq    %xmm0, (%rax)
        movnti  %eax, (%rax)
        movntdq %xmm0, (%rax)
        lddqu   (%rax), %xmm0
        haddps  %xmm1, %xmm2
        addsubpd %xmm1, %xmm2
        movddup %xmm1, %xmm2
        pshufb  %xmm1, %xmm2
        palignr $3, %xmm1, %xmm2
        palignr $3, %mm1, %mm2
        pabsd   %xmm1, %xmm2
        pmulhrsw %mm1, %mm2
        pblendvb %xmm0, %xmm1, %xmm2
        blendvps %xmm0, (%rax), %xmm2
        ptest   %xmm1, %xmm2
        pmovzxbw %xmm1, %xmm2
        pmovsxdq (%rax), %xmm2
        pcmpeqq %xmm1, %xmm2
        movntdqa (%rax), %xmm2
        packusdw %xmm1, %xmm2
        pminsb  %xmm1, %xmm2
        pmulld  %xmm1, %xmm2
        phminposuw %xmm1, %xmm2
        roundps $1, %xmm1, %xmm2
        roundsd $1, (%rax), %xmm2
        blendps $5, %xmm1, %xmm2
        pblendw $5, %xmm1, %xmm2
        pextrb  $1, %xmm1, %eax
        pextrq  $1, %xmm1, %rax
        extractps $1, %xmm1, (%rax)
        pinsrb  $1, %eax, %xmm1
        insertps $1, %xmm1, %xmm2
        pinsrq  $1, %rax, %xmm1
        dpps    $0xff, %xmm1, %xmm2
        mpsadbw $1, %xmm1, %xmm2
        pclmulqdq $0x11, %xmm1, %xmm2
        pcmpestri $1, %xmm1, %xmm2
        pcmpistrm $1, (%rax), %xmm2
        pcmpgtq %xmm1, %xmm2
        aesenc  %xmm1, %xmm2
        aesdeclast (%rax), %xmm2
        aesimc  %xmm1, %xmm2
        aeskeygenassist $1, %xmm1, %xmm2
        sha1rnds4 $1, %xmm1, %xmm2
        sha1nexte %xmm1, %xmm2
        sha256rnds2 %xmm0, %xmm1, %xmm2
        sha256msg2 %xmm1, %xmm2
        gf2p8mulb %xmm1, %xmm2
        gf2p8affineqb $1, %xmm1, %xmm2
        gf2p8affineinvqb $1, (%rax), %xmm2
        extrq   $4, $8, %xmm1
        extrq   %xmm2, %xmm1
        insertq $4, $8, %xmm2, %xmm1
        insertq %xmm2, %xmm1
        movntss %xmm1, (%rax)
        movntsd %xmm1, (%rax)
        pmovmskb %xmm1, %eax
        maskmovdqu %xmm1, %xmm2
        cvtpi2ps %mm0, %xmm1
        cvtps2pi %xmm1, %mm0
        movdq2q %xmm1, %mm0
        movq2dq %mm0, %xmm1
        ldmxcsr (%rax)
        stmxcsr (%rax)
        pi2fd   %mm1, %mm2
        pfadd   (%rax), %mm2
        pfmul   %mm1, %mm2
        pfrcpit2 %mm1, %mm2
        pavgusb %mm1, %mm2
        pswapd  %mm1, %mm2
        pmulhrw 8(%rax), %mm2
