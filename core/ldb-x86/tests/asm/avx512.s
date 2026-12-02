# EVEX: AVX-512 F/BW/DQ/VL/CD/VBMI/VNNI/BF16/FP16, AVX10.2 where llvm-mc
# accepts it, disp8*N, rounding, masking, broadcast, gathers, scatters.
        .text
avx512:
        vaddps  %zmm1, %zmm2, %zmm3
        vaddps  %zmm17, %zmm18, %zmm31{%k7}{z}
        vaddps  {rn-sae}, %zmm1, %zmm2, %zmm3
        vaddps  0x40(%rax), %zmm2, %zmm3
        vaddps  0x44(%rax), %zmm2, %zmm3
        vaddps  4(%rax){1to16}, %zmm2, %zmm3
        vmovdqu64 (%rax), %zmm0
        vmovdqu8 %zmm0, -0x1000(%rsp){%k1}
        vpternlogd $0x96, %zmm1, %zmm2, %zmm3
        vpshufd $1, %zmm1, %zmm2
        vpsrlq  $1, %zmm1, %zmm2
        vprold  $1, %zmm1, %zmm2
        vcmpps  $1, %zmm1, %zmm2, %k1
        vpcmpd  $1, %zmm1, %zmm2, %k1
        vpcmpub $1, (%rax), %zmm2, %k1
        vshufps $1, %zmm1, %zmm2, %zmm3
        vpinsrw $1, %eax, %xmm17, %xmm18
        vpextrw $1, %xmm17, %eax
        vextracti64x4 $1, %zmm1, (%rax)
        vinserti32x8 $1, (%rax), %zmm2, %zmm3
        vpgatherdd (%rax,%zmm1,4), %zmm2{%k1}
        vpscatterqq %zmm2, 8(%rax,%zmm1,8){%k1}
        vgatherpf0dps (%rax,%zmm1,4){%k1}
        vscatterpf1qpd (%rax,%zmm1,8){%k1}
        vpgatherdd (%r17,%zmm30,4), %zmm2{%k1}
        vpconflictd %zmm1, %zmm2
        vplzcntq %zmm1, %zmm2
        vpermb  %zmm1, %zmm2, %zmm3
        vpmultishiftqb %zmm1, %zmm2, %zmm3
        vpdpbusd %zmm1, %zmm2, %zmm3
        vdpbf16ps %zmm1, %zmm2, %zmm3
        vcvtne2ps2bf16 %zmm1, %zmm2, %zmm3
        vpopcntq %zmm1, %zmm2
        vpshldvq %zmm1, %zmm2, %zmm3
        vpshldq $1, %zmm1, %zmm2, %zmm3
        vpcompressb %zmm1, (%rax){%k1}
        vp2intersectd %zmm1, %zmm2, %k2
        vaddph  %zmm1, %zmm2, %zmm3
        vaddsh  (%rax), %xmm2, %xmm3
        vfmadd231ph %zmm1, %zmm2, %zmm3
        vfcmulcph %zmm1, %zmm2, %zmm3
        vcvtph2psx %ymm1, %zmm2
        vmovw   %eax, %xmm1
        vmovw   %xmm1, (%rax)
        vgetmantph $1, %zmm1, %zmm2
        vrndscaleph $1, %zmm1, %zmm2
        vfpclassph $1, %zmm1, %k1
        vcmpph  $1, %zmm1, %zmm2, %k1
        vrcpph  %zmm1, %zmm2
        vscalefph %zmm1, %zmm2, %zmm3
        vgf2p8affineqb $1, %zmm1, %zmm2, %zmm3
        vaesenc %zmm1, %zmm2, %zmm3
        vpclmulqdq $1, %zmm1, %zmm2, %zmm3
        vpmadd52huq %zmm1, %zmm2, %zmm3
        vrangepd $1, %zmm1, %zmm2, %zmm3
        vreducess $1, %xmm1, %xmm2, %xmm3
        vfixupimmpd $1, %zmm1, %zmm2, %zmm3
        vpbroadcastq %rax, %zmm1
        vpbroadcastmb2q %k1, %zmm1
        vmovdqu32 (%rip), %zmm0
        vaddpd  0x12345678(%rip), %zmm1, %zmm2
        kmovq   %k1, %rax
        vaddps  %ymm1, %ymm2, %ymm3
        vaddbf16 %zmm1, %zmm2, %zmm3
        vcvt2ph2bf8 %zmm1, %zmm2, %zmm3
        vminmaxpd $1, %zmm1, %zmm2, %zmm3
        vcomxsd %xmm1, %xmm2
        vmovd   %xmm1, %xmm2
        vpdpbssd %zmm1, %zmm2, %zmm3
        vcvttps2dqs %zmm1, %zmm2
