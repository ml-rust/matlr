//! Linear elastic constitutive laws, Voigt compliance/stiffness matrices, and 3D Bond rotation.
//!
//! Voigt index convention:
//! - Stress vector: `[s_xx, s_yy, s_zz, s_yz, s_xz, s_xy]`
//! - Engineering strain vector: `[e_xx, e_yy, e_zz, 2*e_yz, 2*e_xz, 2*e_xy]`

use serde::{Deserialize, Serialize};

use crate::error::{MatrError, Result, check_finite, check_positive};

/// Tolerance for checking `Q^T Q == I` and `det(Q) == +1` in SO(3).
const SO3_TOL: f64 = 1e-10;

/// Linear elastic constitutive law.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ElasticLaw {
    /// Isotropic linear elasticity parameterized by Young's modulus `E` and Poisson's ratio `nu`.
    Isotropic {
        /// Young's modulus in Pascals (`> 0`).
        e_pa: f64,
        /// Poisson's ratio (`-1.0 < nu < 0.5`).
        nu: f64,
    },
    /// Orthotropic linear elasticity in principal material axes `(x, y, z)`.
    ///
    /// Poisson's ratio `nu_ij` is `-eps_j / eps_i` for uniaxial loading along axis `i`.
    /// Maxwell-Betti symmetry enforces `nu_ji / E_j = nu_ij / E_i`.
    Orthotropic {
        /// Young's modulus along material axis X in Pascals (`> 0`).
        ex_pa: f64,
        /// Young's modulus along material axis Y in Pascals (`> 0`).
        ey_pa: f64,
        /// Young's modulus along material axis Z in Pascals (`> 0`).
        ez_pa: f64,
        /// Poisson's ratio `nu_xy = -eps_y / eps_x`.
        nu_xy: f64,
        /// Poisson's ratio `nu_yz = -eps_z / eps_y`.
        nu_yz: f64,
        /// Poisson's ratio `nu_xz = -eps_z / eps_x`.
        nu_xz: f64,
        /// In-plane shear modulus `G_xy` in Pascals (`> 0`).
        g_xy_pa: f64,
        /// Shear modulus `G_yz` in Pascals (`> 0`).
        g_yz_pa: f64,
        /// Shear modulus `G_xz` in Pascals (`> 0`).
        g_xz_pa: f64,
    },
}

impl ElasticLaw {
    /// Checks thermodynamic positive-definiteness of the compliance matrix using Sylvester's criterion.
    pub fn validate_positive_definite(&self) -> Result<()> {
        match *self {
            Self::Isotropic { e_pa, nu } => {
                check_positive("e_pa", e_pa)?;
                check_finite("nu", nu)?;
                if nu <= -1.0 || nu >= 0.5 {
                    return Err(MatrError::NotPositiveDefinite {
                        reason: format!("isotropic nu={nu} must satisfy -1.0 < nu < 0.5"),
                    });
                }
                Ok(())
            }
            Self::Orthotropic {
                ex_pa,
                ey_pa,
                ez_pa,
                nu_xy,
                nu_yz,
                nu_xz,
                g_xy_pa,
                g_yz_pa,
                g_xz_pa,
            } => {
                check_positive("ex_pa", ex_pa)?;
                check_positive("ey_pa", ey_pa)?;
                check_positive("ez_pa", ez_pa)?;
                check_finite("nu_xy", nu_xy)?;
                check_finite("nu_yz", nu_yz)?;
                check_finite("nu_xz", nu_xz)?;
                check_positive("g_xy_pa", g_xy_pa)?;
                check_positive("g_yz_pa", g_yz_pa)?;
                check_positive("g_xz_pa", g_xz_pa)?;

                let nu_yx = nu_xy * (ey_pa / ex_pa);
                let nu_zy = nu_yz * (ez_pa / ey_pa);
                let nu_zx = nu_xz * (ez_pa / ex_pa);

                let minor_xy = 1.0 - nu_xy * nu_yx;
                if minor_xy <= 0.0 {
                    return Err(MatrError::NotPositiveDefinite {
                        reason: format!("Sylvester 2x2 minor 1 - nu_xy*nu_yx = {minor_xy} <= 0"),
                    });
                }

                let minor_yz = 1.0 - nu_yz * nu_zy;
                if minor_yz <= 0.0 {
                    return Err(MatrError::NotPositiveDefinite {
                        reason: format!("2x2 principal minor 1 - nu_yz*nu_zy = {minor_yz} <= 0"),
                    });
                }

                let minor_xz = 1.0 - nu_xz * nu_zx;
                if minor_xz <= 0.0 {
                    return Err(MatrError::NotPositiveDefinite {
                        reason: format!("2x2 principal minor 1 - nu_xz*nu_zx = {minor_xz} <= 0"),
                    });
                }

                let delta = 1.0
                    - nu_xy * nu_yx
                    - nu_yz * nu_zy
                    - nu_xz * nu_zx
                    - 2.0 * nu_xy * nu_yz * nu_zx;
                if !delta.is_finite() || delta <= 0.0 {
                    return Err(MatrError::NotPositiveDefinite {
                        reason: format!("Sylvester 3x3 determinant factor delta = {delta} <= 0"),
                    });
                }

                Ok(())
            }
        }
    }

    /// Returns the symmetric 6x6 Voigt compliance matrix `S` (`eps_eng = S * sigma`).
    pub fn compliance_voigt(&self) -> Result<[[f64; 6]; 6]> {
        self.validate_positive_definite()?;
        match *self {
            Self::Isotropic { e_pa, nu } => {
                let s11 = 1.0 / e_pa;
                let s12 = -nu / e_pa;
                let s44 = 2.0 * (1.0 + nu) / e_pa;
                Ok([
                    [s11, s12, s12, 0.0, 0.0, 0.0],
                    [s12, s11, s12, 0.0, 0.0, 0.0],
                    [s12, s12, s11, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0, s44, 0.0, 0.0],
                    [0.0, 0.0, 0.0, 0.0, s44, 0.0],
                    [0.0, 0.0, 0.0, 0.0, 0.0, s44],
                ])
            }
            Self::Orthotropic {
                ex_pa,
                ey_pa,
                ez_pa,
                nu_xy,
                nu_yz,
                nu_xz,
                g_xy_pa,
                g_yz_pa,
                g_xz_pa,
            } => {
                let s11 = 1.0 / ex_pa;
                let s22 = 1.0 / ey_pa;
                let s33 = 1.0 / ez_pa;
                let s12 = -nu_xy / ex_pa;
                let s13 = -nu_xz / ex_pa;
                let s23 = -nu_yz / ey_pa;
                Ok([
                    [s11, s12, s13, 0.0, 0.0, 0.0],
                    [s12, s22, s23, 0.0, 0.0, 0.0],
                    [s13, s23, s33, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0, 1.0 / g_yz_pa, 0.0, 0.0],
                    [0.0, 0.0, 0.0, 0.0, 1.0 / g_xz_pa, 0.0],
                    [0.0, 0.0, 0.0, 0.0, 0.0, 1.0 / g_xy_pa],
                ])
            }
        }
    }

    /// Returns the symmetric 6x6 Voigt stiffness matrix `C` (`sigma = C * eps_eng`).
    pub fn stiffness_voigt(&self) -> Result<[[f64; 6]; 6]> {
        self.validate_positive_definite()?;
        match *self {
            Self::Isotropic { e_pa, nu } => {
                let g = e_pa / (2.0 * (1.0 + nu));
                let lambda = e_pa * nu / ((1.0 + nu) * (1.0 - 2.0 * nu));
                let c11 = lambda + 2.0 * g;
                let c12 = lambda;
                Ok([
                    [c11, c12, c12, 0.0, 0.0, 0.0],
                    [c12, c11, c12, 0.0, 0.0, 0.0],
                    [c12, c12, c11, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0, g, 0.0, 0.0],
                    [0.0, 0.0, 0.0, 0.0, g, 0.0],
                    [0.0, 0.0, 0.0, 0.0, 0.0, g],
                ])
            }
            Self::Orthotropic {
                ex_pa,
                ey_pa,
                ez_pa,
                nu_xy,
                nu_yz,
                nu_xz,
                g_xy_pa,
                g_yz_pa,
                g_xz_pa,
            } => {
                let nu_yx = nu_xy * (ey_pa / ex_pa);
                let nu_zy = nu_yz * (ez_pa / ey_pa);
                let nu_zx = nu_xz * (ez_pa / ex_pa);
                let delta = 1.0
                    - nu_xy * nu_yx
                    - nu_yz * nu_zy
                    - nu_xz * nu_zx
                    - 2.0 * nu_xy * nu_yz * nu_zx;

                let c11 = ex_pa * (1.0 - nu_yz * nu_zy) / delta;
                let c22 = ey_pa * (1.0 - nu_xz * nu_zx) / delta;
                let c33 = ez_pa * (1.0 - nu_xy * nu_yx) / delta;
                let c12 = ex_pa * (nu_yx + nu_zx * nu_yz) / delta;
                let c13 = ex_pa * (nu_zx + nu_yx * nu_zy) / delta;
                let c23 = ey_pa * (nu_zy + nu_xy * nu_zx) / delta;

                Ok([
                    [c11, c12, c13, 0.0, 0.0, 0.0],
                    [c12, c22, c23, 0.0, 0.0, 0.0],
                    [c13, c23, c33, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0, g_yz_pa, 0.0, 0.0],
                    [0.0, 0.0, 0.0, 0.0, g_xz_pa, 0.0],
                    [0.0, 0.0, 0.0, 0.0, 0.0, g_xy_pa],
                ])
            }
        }
    }

    /// Computes the 6x6 Voigt stiffness matrix rotated into the global frame by `q` in SO(3).
    ///
    /// Uses the exact Bond transformation `C' = M(q) * C * M(q)^T`, where `M(q)` maps
    /// stress Voigt vectors under `sigma' = q * sigma * q^T`. Strain energy satisfies
    /// `W'(q * eps * q^T) == W(eps)` for every symmetric strain tensor `eps`.
    pub fn rotated_stiffness_voigt(&self, q: [[f64; 3]; 3]) -> Result<[[f64; 6]; 6]> {
        let c = self.stiffness_voigt()?;
        let m = bond_stress_matrix(q)?;
        let mc = matmul_6x6(&m, &c);
        let mt = transpose_6x6(&m);
        Ok(matmul_6x6(&mc, &mt))
    }

    /// Returns the isotropic shear modulus `G` if the law is isotropic.
    pub fn isotropic_shear_modulus_pa(&self) -> Result<Option<f64>> {
        self.validate_positive_definite()?;
        match *self {
            Self::Isotropic { e_pa, nu } => Ok(Some(e_pa / (2.0 * (1.0 + nu)))),
            Self::Orthotropic { .. } => Ok(None),
        }
    }

    /// Returns the isotropic bulk modulus `K` if the law is isotropic.
    pub fn isotropic_bulk_modulus_pa(&self) -> Result<Option<f64>> {
        self.validate_positive_definite()?;
        match *self {
            Self::Isotropic { e_pa, nu } => Ok(Some(e_pa / (3.0 * (1.0 - 2.0 * nu)))),
            Self::Orthotropic { .. } => Ok(None),
        }
    }
}

/// Builds the 6x6 Bond stress transformation matrix `M(q)` for `q` in SO(3).
///
/// Maps Voigt stress `[s_xx, s_yy, s_zz, s_yz, s_xz, s_xy]` under `sigma' = q * sigma * q^T`.
pub fn bond_stress_matrix(q: [[f64; 3]; 3]) -> Result<[[f64; 6]; 6]> {
    validate_so3(&q)?;

    const PAIRS: [(usize, usize); 6] = [(0, 0), (1, 1), (2, 2), (1, 2), (0, 2), (0, 1)];
    let mut m = [[0.0; 6]; 6];

    for (row, &(i, j)) in PAIRS.iter().enumerate() {
        m[row][0] = q[i][0] * q[j][0];
        m[row][1] = q[i][1] * q[j][1];
        m[row][2] = q[i][2] * q[j][2];
        m[row][3] = q[i][1] * q[j][2] + q[i][2] * q[j][1];
        m[row][4] = q[i][0] * q[j][2] + q[i][2] * q[j][0];
        m[row][5] = q[i][0] * q[j][1] + q[i][1] * q[j][0];
    }

    Ok(m)
}

/// Validates that `q` is a proper orthogonal matrix (`Q^T Q == I` and `det(Q) == +1`).
fn validate_so3(q: &[[f64; 3]; 3]) -> Result<()> {
    for row in q {
        for &v in row {
            if !v.is_finite() {
                return Err(MatrError::InvalidRotationMatrix {
                    max_error: f64::NAN,
                });
            }
        }
    }

    let mut max_err = 0.0_f64;
    for i in 0..3 {
        for j in 0..3 {
            let dot = q[0][i] * q[0][j] + q[1][i] * q[1][j] + q[2][i] * q[2][j];
            let target = if i == j { 1.0 } else { 0.0 };
            let err = (dot - target).abs();
            if err > max_err {
                max_err = err;
            }
        }
    }

    let det = q[0][0] * (q[1][1] * q[2][2] - q[1][2] * q[2][1])
        - q[0][1] * (q[1][0] * q[2][2] - q[1][2] * q[2][0])
        + q[0][2] * (q[1][0] * q[2][1] - q[1][1] * q[2][0]);
    let det_err = (det - 1.0).abs();
    if det_err > max_err {
        max_err = det_err;
    }

    if max_err > SO3_TOL {
        return Err(MatrError::InvalidRotationMatrix { max_error: max_err });
    }
    Ok(())
}

/// Multiplies two 6x6 matrices.
fn matmul_6x6(a: &[[f64; 6]; 6], b: &[[f64; 6]; 6]) -> [[f64; 6]; 6] {
    let mut out = [[0.0; 6]; 6];
    for i in 0..6 {
        for j in 0..6 {
            let mut sum = 0.0;
            for k in 0..6 {
                sum += a[i][k] * b[k][j];
            }
            out[i][j] = sum;
        }
    }
    out
}

/// Transposes a 6x6 matrix.
fn transpose_6x6(a: &[[f64; 6]; 6]) -> [[f64; 6]; 6] {
    let mut out = [[0.0; 6]; 6];
    for i in 0..6 {
        for j in 0..6 {
            out[j][i] = a[i][j];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rotate_tensor(q: &[[f64; 3]; 3], t: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
        let mut qt = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                for k in 0..3 {
                    qt[i][j] += q[i][k] * t[k][j];
                }
            }
        }
        let mut out = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                for k in 0..3 {
                    out[i][j] += qt[i][k] * q[j][k];
                }
            }
        }
        out
    }

    fn strain_to_voigt(eps: &[[f64; 3]; 3]) -> [f64; 6] {
        [
            eps[0][0],
            eps[1][1],
            eps[2][2],
            2.0 * eps[1][2],
            2.0 * eps[0][2],
            2.0 * eps[0][1],
        ]
    }

    fn strain_energy(c: &[[f64; 6]; 6], eps_v: &[f64; 6]) -> f64 {
        let mut w = 0.0;
        for i in 0..6 {
            let mut sigma_i = 0.0;
            for j in 0..6 {
                sigma_i += c[i][j] * eps_v[j];
            }
            w += 0.5 * eps_v[i] * sigma_i;
        }
        w
    }

    fn rodrigues_rotation(axis: [f64; 3], angle_rad: f64) -> [[f64; 3]; 3] {
        let norm = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        let x = axis[0] / norm;
        let y = axis[1] / norm;
        let z = axis[2] / norm;
        let c = angle_rad.cos();
        let s = angle_rad.sin();
        let t = 1.0 - c;
        [
            [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
            [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
            [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
        ]
    }

    #[test]
    fn orthotropic_sylvester_pd_rejects_unphysical_poisson_ratios() {
        // Violates 2x2 minor: nu_xy * nu_yx = 0.8 * (0.8 * 2.0) = 1.28 > 1
        let bad_2x2 = ElasticLaw::Orthotropic {
            ex_pa: 10e9,
            ey_pa: 20e9,
            ez_pa: 15e9,
            nu_xy: 0.8,
            nu_yz: 0.2,
            nu_xz: 0.2,
            g_xy_pa: 4e9,
            g_yz_pa: 4e9,
            g_xz_pa: 4e9,
        };
        assert!(matches!(
            bad_2x2.validate_positive_definite(),
            Err(MatrError::NotPositiveDefinite { .. })
        ));

        // Passes all three 2x2 minors (nu = 0.6 => 1 - 0.36 = 0.64 > 0) but violates 3x3 determinant:
        // delta = 1 - 3*(0.36) - 2*(0.216) = -0.512 < 0
        let bad_3x3 = ElasticLaw::Orthotropic {
            ex_pa: 10e9,
            ey_pa: 10e9,
            ez_pa: 10e9,
            nu_xy: 0.6,
            nu_yz: 0.6,
            nu_xz: 0.6,
            g_xy_pa: 3e9,
            g_yz_pa: 3e9,
            g_xz_pa: 3e9,
        };
        assert!(matches!(
            bad_3x3.validate_positive_definite(),
            Err(MatrError::NotPositiveDefinite { .. })
        ));

        // Isotropic Poisson's ratio >= 0.5 or <= -1.0 is rejected
        let bad_iso_high = ElasticLaw::Isotropic {
            e_pa: 70e9,
            nu: 0.5,
        };
        assert!(matches!(
            bad_iso_high.validate_positive_definite(),
            Err(MatrError::NotPositiveDefinite { .. })
        ));
        let bad_iso_low = ElasticLaw::Isotropic {
            e_pa: 70e9,
            nu: -1.0,
        };
        assert!(matches!(
            bad_iso_low.validate_positive_definite(),
            Err(MatrError::NotPositiveDefinite { .. })
        ));
    }

    #[test]
    fn bond_rotation_preserves_strain_energy_to_1e13() -> Result<()> {
        // Strongly anisotropic carbon-fiber composite
        let ortho = ElasticLaw::Orthotropic {
            ex_pa: 135e9,
            ey_pa: 10e9,
            ez_pa: 8.5e9,
            nu_xy: 0.30,
            nu_yz: 0.42,
            nu_xz: 0.28,
            g_xy_pa: 5.0e9,
            g_yz_pa: 3.2e9,
            g_xz_pa: 4.5e9,
        };

        // Check S * C == I_6 first
        let s = ortho.compliance_voigt()?;
        let c = ortho.stiffness_voigt()?;
        let prod = matmul_6x6(&s, &c);
        for (i, row) in prod.iter().enumerate() {
            for (j, &val) in row.iter().enumerate() {
                let expected = if i == j { 1.0 } else { 0.0 };
                assert!((val - expected).abs() < 1e-13);
            }
        }

        // General symmetric 3x3 strain tensor with all 6 components non-zero
        let eps = [
            [1.2e-3, -0.7e-3, 0.45e-3],
            [-0.7e-3, -0.9e-3, 0.6e-3],
            [0.45e-3, 0.6e-3, 0.35e-3],
        ];
        let eps_v = strain_to_voigt(&eps);
        let w_orig = strain_energy(&c, &eps_v);
        assert!(w_orig > 0.0);

        // Test several arbitrary SO(3) rotations
        let cases = [
            ([1.0, 2.0, 3.0], 1.2345),
            ([-0.4, 0.8, -0.2], 2.19),
            ([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_3),
            ([1.0, -1.0, 0.5], 0.777),
        ];

        for (axis, angle) in cases {
            let q = rodrigues_rotation(axis, angle);
            let c_rot = ortho.rotated_stiffness_voigt(q)?;
            let eps_rot = rotate_tensor(&q, &eps);
            let eps_rot_v = strain_to_voigt(&eps_rot);
            let w_rot = strain_energy(&c_rot, &eps_rot_v);
            let rel_err = (w_rot - w_orig).abs() / w_orig;
            assert!(
                rel_err < 1e-13,
                "Bond rotation relative energy error {rel_err:.3e} >= 1e-13"
            );

            // Symmetry of C_rot
            for i in 0..6 {
                for j in 0..6 {
                    let sym_err = (c_rot[i][j] - c_rot[j][i]).abs() / c_rot[0][0].abs().max(1.0);
                    assert!(sym_err < 1e-14);
                }
            }
        }

        Ok(())
    }
}
