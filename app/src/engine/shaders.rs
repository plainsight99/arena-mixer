//! The shaders in shaders.json, each with the layout of its uniform block.
use serde::Deserialize;
use std::collections::HashMap;

/// Where one uniform sits in the uniform block (read by the tests, which check it against the compiler).
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(not(test), allow(dead_code))]
pub struct Uniform {
    pub offset: u32,
}

/// One fragment shader.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(not(test), allow(dead_code))]
pub struct Shader {
    pub source: String,
    pub uniforms: HashMap<String, Uniform>,
    /// Byte length of the uniform block.
    pub size: u32,
    /// Texture names in binding order (binding 2 + index).
    pub textures: Vec<String>,
}

/// Check a fragment shader with the compiler; the error says what is wrong with it.
#[cfg(test)]
pub fn check(source: &str) -> Result<(), String> {
    use naga::front::glsl::{Frontend, Options};
    let module = Frontend::default().parse(&Options::from(naga::ShaderStage::Fragment), source).map_err(|e| format!("{e:?}"))?;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).map_err(|e| format!("{e:?}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All shaders, as stored.
    #[test]
    fn the_compiler_accepts_every_shader() {
        let all: HashMap<String, Shader> = serde_json::from_str(include_str!("shaders.json")).unwrap();
        assert_eq!(all.len(), 101);
        let mut bad: Vec<(String, String)> = all.iter().filter_map(|(k, s)| check(&s.source).err().map(|e| (k.clone(), e))).collect();
        bad.sort();
        for (k, e) in &bad {
            println!("--- {k}\n{}", &e[..e.len().min(600)]);
        }
        // where the compiler puts each uniform has to be where shaders.json says
        let mut wrong = 0;
        for (key, sh) in &all {
            let module = naga::front::glsl::Frontend::default().parse(&naga::front::glsl::Options::from(naga::ShaderStage::Fragment), &sh.source).unwrap();
            for (_, ty) in module.types.iter() {
                if let naga::TypeInner::Struct { members, span } = &ty.inner {
                    for m in members {
                        let name = m.name.clone().unwrap_or_default();
                        let name = name.strip_suffix("_b").unwrap_or(&name);
                        if let Some(u) = sh.uniforms.get(name) {
                            if u.offset != m.offset {
                                wrong += 1;
                                println!("{key}: {name} is at {} for the compiler, {} in the file", m.offset, u.offset);
                            }
                        }
                    }
                    if *span > sh.size {
                        wrong += 1;
                        println!("{key}: block is {span} bytes for the compiler, {} in the file", sh.size);
                    }
                }
            }
        }
        if let Some(sh) = all.get("slice") {
            let module = naga::front::glsl::Frontend::default().parse(&naga::front::glsl::Options::from(naga::ShaderStage::Fragment), &sh.source).unwrap();
            for (_, ty) in module.types.iter() {
                if let naga::TypeInner::Struct { members, span } = &ty.inner {
                    println!("slice block: {span} bytes for the compiler, {} in the file", sh.size);
                    for m in members {
                        println!("  {:?} at {} ({:?})", m.name, m.offset, module.types[m.ty].inner);
                    }
                }
            }
        }
        if let (Ok(key), Some(_)) = (std::env::var("ARENA_SHADER_SHOW"), all.get("slice")) {
            let sh = &all[&key];
            let module = naga::front::glsl::Frontend::default().parse(&naga::front::glsl::Options::from(naga::ShaderStage::Fragment), &sh.source).unwrap();
            let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).unwrap();
            println!("{}", naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty()).unwrap());
        }
        assert_eq!(wrong, 0, "uniform layouts differ");
        println!("{} of {} shaders accepted", all.len() - bad.len(), all.len());
        assert!(bad.is_empty(), "{} shaders refused", bad.len());
    }
}
