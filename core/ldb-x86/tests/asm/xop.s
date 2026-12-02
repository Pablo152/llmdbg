# AMD XOP, FMA4, TBM, LWP.
        .text
xop:
        vpcmov  %xmm1, %xmm2, %xmm3, %xmm4
        vpcmov  (%rax), %ymm2, %ymm3, %ymm4
        vpermil2ps $1, %xmm1, %xmm2, %xmm3, %xmm4
        vprotd  $3, %xmm1, %xmm2
        vprotd  %xmm1, %xmm2, %xmm3
        vpcomb  $1, %xmm1, %xmm2, %xmm3
        vphaddbd %xmm1, %xmm2
        vfrczps %ymm1, %ymm2
        vpmacsdd %xmm1, %xmm2, %xmm3, %xmm4
        vpshab  %xmm1, %xmm2, %xmm3
        vfmaddps %xmm1, %xmm2, %xmm3, %xmm4
        vfmaddsd (%rax), %xmm2, %xmm3, %xmm4
        bextr   $0x1234, %eax, %ebx
        bextr   $0x12345678, (%rax), %rbx
        blcfill %eax, %ebx
        blsic   (%rax), %rbx
        t1mskc  %rax, %rbx
        tzmsk   %eax, %ebx
        llwpcb  %rax
        slwpcb  %rax
        lwpins  $0x12345678, %eax, %ebx
        lwpval  $0x12345678, (%rax), %rbx
        popq    (%rax)
        popq    8(%rsp)
