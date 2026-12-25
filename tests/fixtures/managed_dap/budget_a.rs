#[inline(never)]
fn dispatch(allowed:u32, elapsed_ms:u32, reserve_ms:u32, work_ms:u32)->bool{
    let remaining=allowed.saturating_sub(elapsed_ms).saturating_sub(reserve_ms);
    let accepted=work_ms<=remaining;
    std::hint::black_box(accepted);
    accepted
}
fn run(seconds:u32,elapsed:u32,work:u32)->bool{
    let budget_ms=seconds*1000;
    let reserve_ms=100;
    let measured_ms=elapsed*1000;
    dispatch(budget_ms,measured_ms,reserve_ms,work)
}
fn main(){println!("accepted={}",run(12,1200,4000));}
#[test] fn ordinary_millisecond_elapsed(){assert!(run(12,1200,4000));}
#[test] fn excessive_job_rejected(){assert!(!run(12,9000,4000));}
