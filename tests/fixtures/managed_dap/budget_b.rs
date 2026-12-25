#[inline(never)]
fn permit(capacity:u32, used:u32, reserve:u32, incoming:u32)->bool{
    let available=capacity.saturating_sub(used).saturating_sub(reserve);
    let accepted=incoming<=available;
    std::hint::black_box(accepted);
    accepted
}
fn run(capacity_kib:u32,used_bytes:u32,incoming_bytes:u32)->bool{
    let total_bytes=capacity_kib*1024;
    let used=used_bytes*1024;
    let reserved=512;
    permit(total_bytes,used,reserved,incoming_bytes)
}
fn main(){println!("accepted={}",run(64,4096,16000));}
#[test] fn ordinary_byte_workload(){assert!(run(64,4096,16000));}
#[test] fn excessive_work_rejected(){assert!(!run(64,60000,16000));}
