use monstertruck_io::cadmpeg::{ImportedBody, ImportedSheet};
use monstertruck_meshing::prelude::*;
use monstertruck_topology::compress::CompressedShell;
use openecraft_parts::import3d::ImportOptions;
use openecraft_parts::{Mesh3d, MeshBuilder, MAX_TRIANGLES};

mod legacy;
mod native;

/// Chord tolerance relative to shell size; coarser steps bound the triangle count.
const TOLERANCES: [f64; 4] = [0.002, 0.006, 0.02, 0.06];

/// The chord tolerances tried in turn with the factor of the tessellation quality
/// (`Tessellation::factor`): the steps times the factor, then the steps of the normal
/// quality that are coarser still, so that a fine quality never gives up on a model the
/// normal one keeps within [`MAX_TRIANGLES`].
fn tolerances(factor: f64) -> Vec<f64> {
    let mut out: Vec<f64> = TOLERANCES.iter().map(|t| t * factor).collect();
    let last = out[out.len() - 1];
    out.extend(TOLERANCES.into_iter().filter(|t| *t > last));
    out
}

pub(crate) fn body_shells(body: ImportedBody) -> Vec<ImportedSheet> {
    match body {
        ImportedBody::Solid(solid) => solid.boundaries,
        ImportedBody::Sheet(sheet) => vec![sheet],
    }
}

fn shell_size<C, S>(shell: &CompressedShell<Point3, C, S>) -> f64 {
    let bdd: BoundingBox<Point3> = shell.vertices.iter().collect();
    bdd.diameter()
}

fn tessellate<C, S>(
    shells: &[(CompressedShell<Point3, C, S>, Matrix4)],
    relative: f64,
    unit: f64,
    extra: &[[[f32; 3]; 3]],
) -> Result<Mesh3d, String>
where
    CompressedShell<Point3, C, S>: RobustMeshableShape,
    <CompressedShell<Point3, C, S> as RobustMeshableShape>::MeshedShape: MeshedShape,
{
    let mut b = MeshBuilder::new();
    for (shell, matrix) in shells {
        let tolerance = f64::max(shell_size(shell) * relative, TOLERANCE);
        let mesh = shell.robust_triangulation(tolerance).to_polygon();
        let pos: Vec<[f32; 3]> = mesh
            .positions()
            .iter()
            .map(|p| {
                let q = matrix.transform_point(*p);
                [
                    (q.x * unit) as f32,
                    (q.y * unit) as f32,
                    (q.z * unit) as f32,
                ]
            })
            .collect();
        for face in mesh.face_iter() {
            for k in 1..face.len().saturating_sub(1) {
                b.triangle(pos[face[0].pos], pos[face[k].pos], pos[face[k + 1].pos])?;
            }
        }
    }
    for t in extra {
        b.triangle(t[0], t[1], t[2])?;
    }
    b.finish()
}

/// Tessellates placed shells into a mesh in mm (`unit`: mm per model unit; `factor`: of
/// the tessellation quality). Fine details are tessellated more coarsely if the mesh would
/// exceed [`MAX_TRIANGLES`].
pub(crate) fn mesh_shells<C, S>(
    shells: &[(CompressedShell<Point3, C, S>, Matrix4)],
    unit: f64,
    factor: f64,
) -> Result<Mesh3d, String>
where
    CompressedShell<Point3, C, S>: RobustMeshableShape,
    <CompressedShell<Point3, C, S> as RobustMeshableShape>::MeshedShape: MeshedShape,
{
    mesh_shells_with(shells, unit, &[], factor)
}

/// Like [`mesh_shells`], with triangles (mm) that are already tessellated.
pub(crate) fn mesh_shells_with<C, S>(
    shells: &[(CompressedShell<Point3, C, S>, Matrix4)],
    unit: f64,
    extra: &[[[f32; 3]; 3]],
    factor: f64,
) -> Result<Mesh3d, String>
where
    CompressedShell<Point3, C, S>: RobustMeshableShape,
    <CompressedShell<Point3, C, S> as RobustMeshableShape>::MeshedShape: MeshedShape,
{
    let mut last = String::new();
    for relative in tolerances(factor) {
        match tessellate(shells, relative, unit, extra) {
            Ok(mesh) => return Ok(mesh),
            Err(e) if e.contains(&MAX_TRIANGLES.to_string()) => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// The import settings of 3D data of the user's settings (roadmap F27B.9), which the
/// `parse_*` functions without options read with.
pub fn import_options() -> ImportOptions {
    openecraft_core::settings::import_options()
}

/// Reads STEP solids and surface models into a mesh in mm, with the import settings of
/// the user. Wire bodies are omitted.
pub fn parse_step(bytes: &[u8]) -> Result<Mesh3d, String> {
    parse_step_without(bytes, &|_| false)
}

/// Reads STEP without products whose names `skip` accepts and their descendants, with the
/// import settings of the user.
pub fn parse_step_without(bytes: &[u8], skip: &dyn Fn(&str) -> bool) -> Result<Mesh3d, String> {
    parse_step_with(bytes, skip, &import_options())
}

/// Reads STEP as [`parse_step_without`] with `options`: the tessellation quality, the unit
/// of a file without a length unit, the bodies kept and the up axis.
pub fn parse_step_with(bytes: &[u8], skip: &dyn Fn(&str) -> bool, options: &ImportOptions) -> Result<Mesh3d, String> {
    native::read(bytes, skip, options).map(|mesh| options.finish(mesh))
}

#[cfg(test)]
mod tests;
