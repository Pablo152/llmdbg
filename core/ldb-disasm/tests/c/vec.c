/* Compiled by tests/sweep.rs with several -march levels (x86-64-v2/v3/v4,
   sapphirerapids, znver4) so that the corpus has the SSE, AVX, AVX2, FMA
   and AVX-512 code compilers emit: auto-vectorised loops, and intrinsics
   for instructions loops rarely produce. */
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <math.h>
#include <immintrin.h>

void saxpy(float *y, const float *x, float a, size_t n) { for (size_t i = 0; i < n; i++) y[i] += a * x[i]; }
void daxpy(double *y, const double *x, double a, size_t n) { for (size_t i = 0; i < n; i++) y[i] += a * x[i]; }
double dot(const double *a, const double *b, size_t n) { double s = 0; for (size_t i = 0; i < n; i++) s += a[i] * b[i]; return s; }
float fdot(const float *a, const float *b, size_t n) { float s = 0; for (size_t i = 0; i < n; i++) s += a[i] * b[i]; return s; }
void gather(int *out, const int *tab, const int *idx, size_t n) { for (size_t i = 0; i < n; i++) out[i] = tab[idx[i]]; }
void gatherd(double *out, const double *tab, const long *idx, size_t n) { for (size_t i = 0; i < n; i++) out[i] = tab[idx[i]]; }
void scatter(int *tab, const int *idx, const int *v, size_t n) { for (size_t i = 0; i < n; i++) tab[idx[i]] = v[i]; }
unsigned popc(const unsigned long *a, size_t n) { unsigned c = 0; for (size_t i = 0; i < n; i++) c += __builtin_popcountl(a[i]); return c; }
void conv(short *o, const unsigned char *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = (short)a[i] * 3 - 7; }
void narrow(unsigned char *o, const int *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = (unsigned char)a[i]; }
void f2i(int *o, const float *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = (int)a[i]; }
void d2f(float *o, const double *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = (float)a[i]; }
void l2d(double *o, const long *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = (double)a[i]; }
void u2f(float *o, const unsigned *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = (float)a[i]; }
void mask(float *o, const float *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = a[i] > 0 ? sqrtf(a[i]) : -a[i]; }
void minmax(int *o, const int *a, const int *b, size_t n) { for (size_t i = 0; i < n; i++) o[i] = a[i] < b[i] ? a[i] : b[i] + (a[i] > 5 ? a[i] : 5); }
void absq(long *o, const long *a, size_t n) { for (size_t i = 0; i < n; i++) o[i] = a[i] < 0 ? -a[i] : a[i]; }
void shifts(unsigned *o, const unsigned *a, const unsigned *s, size_t n) { for (size_t i = 0; i < n; i++) o[i] = (a[i] << s[i]) | (a[i] >> 3); }
void mul64(unsigned long *o, const unsigned long *a, const unsigned long *b, size_t n) { for (size_t i = 0; i < n; i++) o[i] = a[i] * b[i]; }
void bytes(unsigned char *o, const unsigned char *a, const unsigned char *b, size_t n) { for (size_t i = 0; i < n; i++) o[i] = (a[i] + b[i] + 1) / 2 ^ (a[i] > b[i] ? a[i] : b[i]); }
size_t find0(const char *s, size_t n) { for (size_t i = 0; i < n; i++) if (s[i] == 0) return i; return n; }
void copyit(char *d, const char *s, size_t n) { memcpy(d, s, n); }
double sumd(const double *a, size_t n) { double s = 0; for (size_t i = 0; i < n; i++) s += a[i]; return s; }
long sw(int k, long a) { switch (k) { case 0: return a+1; case 1: return a*3; case 2: return a-9; case 3: return a<<2; case 4: return a^7; case 5: return a/3; default: return 0; } }
long double ld(long double a, long double b) { return a * b + 1.5L; }

#if defined(__AVX512F__)
__m512 t_ps(__m512 a, __m512 b, __mmask16 k, const float *p) {
  a = _mm512_mask_add_ps(a, k, a, b);
  a = _mm512_maskz_mul_ps(k, a, _mm512_set1_ps(*p));
  a = _mm512_add_round_ps(a, b, _MM_FROUND_TO_NEG_INF | _MM_FROUND_NO_EXC);
  a = _mm512_getexp_ps(a);
  a = _mm512_getmant_ps(a, _MM_MANT_NORM_1_2, _MM_MANT_SIGN_src);
  a = _mm512_roundscale_ps(a, 3);
  a = _mm512_scalef_ps(a, b);
  a = _mm512_rcp14_ps(a);
  a = _mm512_rsqrt14_ps(a);
  a = _mm512_permutex2var_ps(a, _mm512_set1_epi32(3), b);
  a = _mm512_permutexvar_ps(_mm512_set1_epi32(1), a);
  a = _mm512_fixupimm_ps(a, b, _mm512_set1_epi32(7), 5);
  a = _mm512_mask_compress_ps(a, k, b);
  a = _mm512_mask_expand_ps(a, k, b);
  a = _mm512_mask_blend_ps(k, a, b);
  a = _mm512_shuffle_f32x4(a, b, 0x1b);
  a = _mm512_insertf32x8(a, _mm512_castps512_ps256(b), 1);
  return _mm512_fmadd_round_ps(a, b, a, _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC);
}
__m512d t_pd(__m512d a, __m512d b, __mmask8 k, const double *p) {
  a = _mm512_mask_sub_pd(a, k, a, _mm512_set1_pd(*p));
  a = _mm512_range_pd(a, b, 5);
  a = _mm512_reduce_pd(a, 4);
  a = _mm512_max_round_pd(a, b, _MM_FROUND_NO_EXC);
  a = _mm512_fmsubadd_pd(a, b, a);
  a = _mm512_cvtepi64_pd(_mm512_cvtpd_epi64(a));
  a = _mm512_cvtepu64_pd(_mm512_cvttpd_epu64(a));
  a = _mm512_mask_compress_pd(a, k, b);
  a = _mm512_insertf64x4(a, _mm512_extractf64x4_pd(b, 1), 0);
  return a;
}
__m512i t_epi(__m512i a, __m512i b, __mmask64 k, __mmask16 k16, const int *p) {
  a = _mm512_ternarylogic_epi32(a, b, a, 0x96);
  a = _mm512_ternarylogic_epi64(a, b, _mm512_set1_epi64(*(const long long *)p), 0xe8);
  a = _mm512_conflict_epi32(a);
  a = _mm512_lzcnt_epi64(a);
  a = _mm512_mask_add_epi8(a, k, a, b);
  a = _mm512_maskz_subs_epu16(k, a, b);
  a = _mm512_permutex2var_epi16(a, b, a);
  a = _mm512_rol_epi32(a, 7);
  a = _mm512_rorv_epi64(a, b);
  a = _mm512_srai_epi64(a, 9);
  a = _mm512_sllv_epi16(a, b);
  a = _mm512_alignr_epi32(a, b, 3);
  a = _mm512_alignr_epi8(a, b, 3);
  a = _mm512_dbsad_epu8(a, b, 1);
  a = _mm512_mask_blend_epi32(k16, a, b);
  a = _mm512_movm_epi8(k);
  a = _mm512_broadcastmw_epi32(k16);
  a = _mm512_i32gather_epi32(a, p, 4);
  _mm512_i32scatter_epi32((void *)p, a, b, 4);
  __mmask16 m = _mm512_cmp_epi32_mask(a, b, _MM_CMPINT_LE) & _mm512_cmpneq_epu32_mask(a, b) & _mm512_test_epi32_mask(a, b);
  __mmask64 m8 = _mm512_cmplt_epi8_mask(a, b) | _mm512_movepi8_mask(b);
  a = _mm512_mask_mov_epi32(a, m, b);
  a = _mm512_mask_mov_epi8(a, m8, b);
  __m256i y = _mm512_cvtepi32_epi16(a);
  y = _mm256_or_si256(y, _mm512_cvtusepi64_epi32(a));
  __m128i x = _mm512_cvtsepi64_epi8(a);
  a = _mm512_inserti64x4(a, y, 1);
  return _mm512_inserti32x4(a, x, 2);
}
#if defined(__AVX512VPOPCNTDQ__) && defined(__AVX512BITALG__) && defined(__AVX512VBMI__) && defined(__AVX512VBMI2__) && defined(__AVX512VNNI__) && defined(__AVX512IFMA__) && defined(__GFNI__) && defined(__VAES__) && defined(__VPCLMULQDQ__)
__m512i t_ext(__m512i a, __m512i b, __mmask64 k) {
  a = _mm512_popcnt_epi32(a);
  a = _mm512_popcnt_epi8(a);
  a = _mm512_multishift_epi64_epi8(a, b);
  a = _mm512_permutexvar_epi8(a, b);
  a = _mm512_shldi_epi32(a, b, 5);
  a = _mm512_shrdv_epi64(a, b, a);
  a = _mm512_dpbusd_epi32(a, b, a);
  a = _mm512_dpwssds_epi32(a, b, a);
  a = _mm512_madd52lo_epu64(a, b, a);
  a = _mm512_madd52hi_epu64(a, b, a);
  a = _mm512_gf2p8affine_epi64_epi8(a, b, 1);
  a = _mm512_gf2p8mul_epi8(a, b);
  a = _mm512_aesenc_epi128(a, b);
  a = _mm512_clmulepi64_epi128(a, b, 0x11);
  a = _mm512_mask_compress_epi8(a, k, b);
  a = _mm512_maskz_expand_epi16((__mmask32)k, a);
  __mmask64 m8 = _mm512_bitshuffle_epi64_mask(a, b);
  return _mm512_mask_mov_epi8(a, m8, b);
}
#endif
__m256 t_vl(__m256 a, __m256 b, __mmask8 k, const float *p) {
  a = _mm256_mask_fmadd_ps(a, k, b, _mm256_set1_ps(*p));
  a = _mm256_maskz_permutexvar_ps(k, _mm256_set1_epi32(2), a);
  a = _mm256_fpclass_ps_mask(a, 0x22) ? a : b;
  return _mm256_mask_cvtepi32_ps(a, k, _mm256_castps_si256(b));
}
__m128 t_sc(__m128 a, __m128 b, __mmask8 k, const float *p) {
  a = _mm_mask_add_ss(a, k, a, b);
  a = _mm_add_round_ss(a, b, _MM_FROUND_TO_POS_INF | _MM_FROUND_NO_EXC);
  a = _mm_getexp_ss(a, b);
  a = _mm_fixupimm_ss(a, b, _mm_castps_si128(a), 1);
  a = _mm_cvt_roundsd_ss(a, _mm_castps_pd(b), _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);
  a = _mm_cvtu32_ss(a, (unsigned)*p);
  return _mm_mask_load_ss(a, k, p);
}
#endif

#if defined(__AVX2__)
__m256i t_avx2(__m256i a, __m256i b, const int *p) {
  a = _mm256_permutevar8x32_epi32(a, b);
  a = _mm256_permute4x64_epi64(a, 0x4e);
  a = _mm256_blend_epi32(a, b, 0x55);
  a = _mm256_sllv_epi64(a, b);
  a = _mm256_i32gather_epi32(p, a, 4);
  a = _mm256_mask_i64gather_epi64(a, (const long long *)p, b, a, 8);
  a = _mm256_maskload_epi32(p, a);
  a = _mm256_mpsadbw_epu8(a, b, 3);
  a = _mm256_alignr_epi8(a, b, 7);
  a = _mm256_shuffle_epi8(a, b);
  a = _mm256_packus_epi32(a, b);
  a = _mm256_madd_epi16(a, b);
  a = _mm256_inserti128_si256(a, _mm256_extracti128_si256(b, 1), 0);
  return _mm256_permute2x128_si256(a, b, 0x31);
}
__m256 t_avx(__m256 a, __m256 b, const float *p) {
  a = _mm256_dp_ps(a, b, 0xf1);
  a = _mm256_round_ps(a, _MM_FROUND_TO_ZERO);
  a = _mm256_blendv_ps(a, b, a);
  a = _mm256_cmp_ps(a, b, _CMP_NGE_UQ);
  a = _mm256_permute_ps(a, 0x1b);
  a = _mm256_hadd_ps(a, b);
  a = _mm256_insertf128_ps(a, _mm_load_ps(p), 1);
  a = _mm256_maskload_ps(p, _mm256_castps_si256(a));
  a = _mm256_cvtph_ps(_mm256_cvtps_ph(a, 0));
  a = _mm256_fnmsub_ps(a, b, a);
  return _mm256_addsub_ps(a, b);
}
unsigned long t_bmi(unsigned long a, unsigned long b) {
  return _pdep_u64(a, b) ^ _pext_u64(b, a) ^ _bzhi_u64(a, 9) ^ _blsr_u64(a) ^ _andn_u64(a, b) ^ _bextr_u64(a, 3, 7) ^ (a >> (b & 63)) ^ _lzcnt_u64(b) ^ _tzcnt_u64(a);
}
#endif

int main(int c, char **v) { float y[64], x[64]; memset(x, c, sizeof x); saxpy(y, x, 2.0f, 64); return (int)y[3] + (int)sw(c, (long)v); }
