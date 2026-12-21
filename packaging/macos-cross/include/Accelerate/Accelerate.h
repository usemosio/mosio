/* The part of Accelerate that whisper.cpp's ggml calls, for the macOS cross build on Linux (scripts/macos-cross-build.sh).
 *
 * Written for Mosio from Apple's public API reference and the standard CBLAS interface; no Apple SDK file is copied. A
 * build on a Mac uses the SDK's real header instead, and this one is never on its include path there.
 *
 * As in Apple's header: with ACCELERATE_NEW_LAPACK and ACCELERATE_LAPACK_ILP64 (ggml's CMakeLists defines both),
 * cblas_sgemm binds to the 64-bit-integer entry point `cblas_sgemm$NEWLAPACK$ILP64` (macOS 13.3 and later); without them,
 * to the classic `cblas_sgemm` every macOS has. The release build undoes the two defines (.cargo/config.toml).
 */
#ifndef MOSIO_CROSS_ACCELERATE_H
#define MOSIO_CROSS_ACCELERATE_H

#ifdef __cplusplus
extern "C" {
#endif

/* vDSP (vecLib) */
typedef long vDSP_Stride;
typedef unsigned long vDSP_Length;

void vDSP_vadd(const float *A, vDSP_Stride IA, const float *B, vDSP_Stride IB, float *C, vDSP_Stride IC, vDSP_Length N);
void vDSP_vsub(const float *B, vDSP_Stride IB, const float *A, vDSP_Stride IA, float *C, vDSP_Stride IC, vDSP_Length N);
void vDSP_vmul(const float *A, vDSP_Stride IA, const float *B, vDSP_Stride IB, float *C, vDSP_Stride IC, vDSP_Length N);
void vDSP_vdiv(const float *B, vDSP_Stride IB, const float *A, vDSP_Stride IA, float *C, vDSP_Stride IC, vDSP_Length N);
void vDSP_vsadd(const float *A, vDSP_Stride IA, const float *B, float *C, vDSP_Stride IC, vDSP_Length N);
void vDSP_vsmul(const float *A, vDSP_Stride IA, const float *B, float *C, vDSP_Stride IC, vDSP_Length N);
void vDSP_vsmsa(const float *A, vDSP_Stride IA, const float *B, const float *C, float *D, vDSP_Stride ID, vDSP_Length N);
void vDSP_sve(const float *A, vDSP_Stride IA, float *C, vDSP_Length N);
void vDSP_maxv(const float *A, vDSP_Stride IA, float *C, vDSP_Length N);
void vDSP_measqv(const float *A, vDSP_Stride IA, float *C, vDSP_Length N);
void vvexpf(float *y, const float *x, const int *n);

/* CBLAS (the standard C interface to BLAS; enum values as in netlib's cblas.h) */
enum CBLAS_ORDER { CblasRowMajor = 101, CblasColMajor = 102 };
enum CBLAS_TRANSPOSE { CblasNoTrans = 111, CblasTrans = 112, CblasConjTrans = 113 };
typedef enum CBLAS_ORDER CBLAS_ORDER;
typedef enum CBLAS_TRANSPOSE CBLAS_TRANSPOSE;

#if defined(ACCELERATE_NEW_LAPACK) && defined(ACCELERATE_LAPACK_ILP64)
void cblas_sgemm(const enum CBLAS_ORDER Order, const enum CBLAS_TRANSPOSE TransA, const enum CBLAS_TRANSPOSE TransB,
                 const long M, const long N, const long K, const float alpha, const float *A, const long lda,
                 const float *B, const long ldb, const float beta, float *C, const long ldc)
    __asm("_cblas_sgemm$NEWLAPACK$ILP64");
#else
void cblas_sgemm(const enum CBLAS_ORDER Order, const enum CBLAS_TRANSPOSE TransA, const enum CBLAS_TRANSPOSE TransB,
                 const int M, const int N, const int K, const float alpha, const float *A, const int lda,
                 const float *B, const int ldb, const float beta, float *C, const int ldc);
#endif

#ifdef __cplusplus
}
#endif

#endif
