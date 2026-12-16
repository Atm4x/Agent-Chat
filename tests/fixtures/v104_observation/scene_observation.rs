use rune_motion::{Mount,NodeId,NodeSpec,Prop,PropClass,Rect,Scene};
const HOVER: Prop<f32> = Prop::custom(73,PropClass::Opacity);
fn inspect(scene:&Scene, enabled:bool, step:usize, ids:&[NodeId]) {
    println!("step={step} changed={:?}",scene.changed());
    for &id in ids {
        println!("{} {:?} {:?} {:?} {:?}",id.0,scene.presented(id),scene.exact_rect(id),scene.exact_rest(id),scene.get(id,HOVER));
    }
    for p in scene.changed() {
        let mask=scene.paint_observation_mask(p.node);
        if enabled { assert!(mask.is_some_and(|m| m&(3|1<<15)!=0)); }
        else { assert!(mask.is_none()); }
    }
}
fn main() {
    let enabled=std::env::var_os("RUNE_PAINT_FRESH_PROFILE").is_some_and(|x|x=="1");
    for count in [2,8,64,256] {
        let mut scene=Scene::new(); let ids:Vec<_>=(1..=count).map(NodeId).collect();
        let parent=ids[0]; let child=ids[1];
        for (i,&id) in ids.iter().enumerate() {
            let mut spec=NodeSpec::new(Rect::new((i%3) as f32, i as f32, 100.0,20.0));
            if i>0 {spec=spec.parent(parent);}
            scene.insert(id,spec,Mount::Initial);
        }
        scene.frame_at(0.0); inspect(&scene,enabled,0,&ids);
        if enabled { assert!(scene.paint_observation_mask(parent).unwrap() & (1<<2)!=0); }
        scene.set(parent,HOVER,0.25);scene.frame_at(0.01);inspect(&scene,enabled,1,&ids);
        let a=scene.presented(parent).unwrap();let b=scene.presented(child).unwrap();
        scene.set(parent,HOVER,0.75);scene.frame_at(0.02);inspect(&scene,enabled,2,&ids);
        assert_eq!(a,scene.presented(parent).unwrap());assert_eq!(b,scene.presented(child).unwrap());
        if enabled {
            assert_eq!(scene.paint_observation_mask(parent),Some(1));
            assert_eq!(scene.paint_observation_mask(child),Some(2));
        }
        scene.land_frame(parent,Rect::new(0.001,0.0,100.0,20.0));
        scene.present();inspect(&scene,enabled,3,&ids);
        if enabled {assert!(scene.paint_observation_mask(child).unwrap() & (1<<8)!=0);}
        scene.land_frame(parent,Rect::new(0.0,5.0,100.0,20.0));scene.present();inspect(&scene,enabled,4,&ids);
        if enabled {let mask=scene.paint_observation_mask(child).unwrap();assert!(mask & (1<<4)!=0 && mask & (1<<8)!=0);}
        scene.frame_at(0.03);inspect(&scene,enabled,5,&ids);
        // A set followed by present() can also be touched by the next frame's store tick.
        if enabled { assert_eq!(scene.paint_observation_mask(parent).is_some(), scene.changed().iter().any(|p|p.node==parent)); }
        scene.frame_at(0.035); inspect(&scene,enabled,55,&ids);
        assert!(scene.changed().is_empty());
        if enabled { assert_eq!(scene.paint_observation_mask(parent),None); }
        scene.set_pixel_scale(1.25);scene.frame_at(0.04);inspect(&scene,enabled,6,&ids);
        scene.set(child,HOVER,0.5);scene.present();inspect(&scene,enabled,7,&ids);
        if enabled { assert!(scene.paint_observation_mask(child).unwrap()&1!=0); }
    }
}
