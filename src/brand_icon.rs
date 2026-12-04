//! Shared original soundwave brand, rasterized without external image assets.
pub const BACK:[u8;3]=[38,60,88];
pub const WAVE:[u8;3]=[125,184,255];
pub fn rgba(size:u32)->Vec<u8>{
 let mut out=Vec::with_capacity((size*size*4) as usize);
 // Four-by-four supersampling gives rounded corners and readable small-size strokes.
 for y in 0..size{for x in 0..size{
  let mut sum=[0u32;3];let mut covered=0u32;
  for sy in 0..4{for sx in 0..4{
   let px=(x as f32+(sx as f32+0.5)/4.)*40./size as f32;
   let py=(y as f32+(sy as f32+0.5)/4.)*40./size as f32;
   let dx=(px-20.).abs()-8.5;let dy=(py-20.).abs()-8.5;
   if dx.max(0.).hypot(dy.max(0.))>10.5{continue;}
   let mut color=BACK;
   for (i,h) in [9.,20.,29.,17.,10.].iter().copied().enumerate(){
    let cx=8.6+i as f32*5.7;let vertical=((py-20.).abs()-(h/2.-1.5)).max(0.);
    if (px-cx).hypot(vertical)<=1.5{color=WAVE;break;}
   }
   covered+=1;for i in 0..3{sum[i]+=color[i] as u32;}
  }}
  if covered==0{out.extend_from_slice(&[0,0,0,0]);}else{out.extend_from_slice(&[(sum[0]/covered) as u8,(sum[1]/covered) as u8,(sum[2]/covered) as u8,(covered*255/16) as u8]);}
 }}
 out
}
#[cfg(test)]mod tests{use super::*;#[test]fn sizes_and_transparency(){for n in [16,24,32,48,64,128,256]{let v=rgba(n);assert_eq!(v.len(),(n*n*4)as usize);assert_eq!(v[3],0);assert_eq!(v[((n/2*n+n/2)*4+3)as usize],255);assert!(v.chunks_exact(4).any(|p|p[..3]==WAVE));}}}
