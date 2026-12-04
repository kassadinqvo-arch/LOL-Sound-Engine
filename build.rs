#[cfg(windows)]
#[path="src/brand_icon.rs"] mod brand_icon;
#[cfg(windows)]
fn ico()->Vec<u8>{
 let sizes=[16u32,24,32,48,64,128,256];let mut entries=Vec::new();let mut images=Vec::new();let mut offset=6+16*sizes.len() as u32;
 for n in sizes{
  let pixels=brand_icon::rgba(n);
  let mask_stride=((n+31)/32)*4;
  let mut dib=Vec::new();
  dib.extend_from_slice(&40u32.to_le_bytes());dib.extend_from_slice(&n.to_le_bytes());dib.extend_from_slice(&(n*2).to_le_bytes());
  dib.extend_from_slice(&1u16.to_le_bytes());dib.extend_from_slice(&32u16.to_le_bytes());
  for v in [0u32,n*n*4,0,0,0,0]{dib.extend_from_slice(&v.to_le_bytes());}
  for y in (0..n).rev(){for x in 0..n{let i=((y*n+x)*4)as usize;dib.extend_from_slice(&[pixels[i+2],pixels[i+1],pixels[i],pixels[i+3]]);}}
  for y in (0..n).rev(){let mut mask=vec![0u8;mask_stride as usize];for x in 0..n{if pixels[((y*n+x)*4+3)as usize]==0{mask[(x/8)as usize]|=1<<(7-x%8);}}dib.extend(mask);}
  entries.extend_from_slice(&[n as u8,n as u8,0,0]);entries.extend_from_slice(&1u16.to_le_bytes());entries.extend_from_slice(&32u16.to_le_bytes());entries.extend_from_slice(&(dib.len() as u32).to_le_bytes());entries.extend_from_slice(&offset.to_le_bytes());
  offset+=dib.len() as u32;images.extend(dib);
 }
 let mut out=vec![0,0,1,0];out.extend_from_slice(&(sizes.len()as u16).to_le_bytes());out.extend(entries);out.extend(images);out
}
fn main(){
 println!("cargo:rerun-if-changed=src/brand_icon.rs");
 println!("cargo:rerun-if-changed=build.rs");
 #[cfg(windows)]{
  let path=std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("LOL_Sound_Engine.ico");
  std::fs::write(&path,ico()).expect("write app icon");
  let mut res=winres::WindowsResource::new();res.set_icon(path.to_str().expect("icon path"));res.set("ProductName","LOL Sound Engine");res.set("FileDescription","LOL Sound Engine");res.compile().expect("embed Windows icon resource");
 }
}
