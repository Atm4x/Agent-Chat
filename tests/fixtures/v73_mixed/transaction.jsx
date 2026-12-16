state chosen='';state clicks=0;state ids=['a','b'];
collection audit={schema:{revision:'number'},capacity:2,rows:[{id:'a',values:{revision:0}},{id:'b',values:{revision:0}}]};
<Graphics><SceneGroup each={ids} capacity={2} as="id" key={id}><SceneBlock id="cell" onClick={()=>{setChosen(id);setClicks(clicks+1);update(audit,id,{revision:clicks+1});move(audit,id);}}>{id}</SceneBlock></SceneGroup></Graphics>
