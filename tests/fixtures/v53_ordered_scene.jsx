state picked = "";
state showGroup = true;
<Card title="Ordered scene">
  <Button onClick={() => setShowGroup(!showGroup)}>Toggle assembly</Button>
  <Graphics width={360} height={200} selection="picked" centered={true}>
    <SceneShape id="back" geometry={{kind:"rect",at:[10,10],size:[340,180]}} fill="#233c62" selectable={true}/>
    <SceneLabel at={[15,165]} size={[110,20]}>Background</SceneLabel>
    <SceneGroup translate={[70,30]} visible={showGroup}>
      <SceneShape id="middle" geometry={{kind:"rect",at:[0,0],size:[220,130]}} fill="#257b83" selectable={true}/>
      <SceneGroup translate={[80,40]}>
        <SceneShape id="core" geometry={{kind:"rect",at:[0,0],size:[90,70]}} fill="#a475ce" selectable={true}/>
        <SceneLabel at={[3,3]} size={[84,18]}>Core</SceneLabel>
      </SceneGroup>
      <SceneShape id="cap" geometry={{kind:"rect",at:[100,65],size:[80,35]}} fill="#d5a74e" selectable={true}/>
      <SceneLabel at={[0,3]} size={[80,18]}>Assembly</SceneLabel>
    </SceneGroup>
    <SceneShape id="front" geometry={{kind:"rect",at:[190,105],size:[35,55]}} fill="#e35b62" selectable={true}/>
    <SceneLabel at={[230,165]} size={[110,20]}>Foreground</SceneLabel>
  </Graphics>
  <Text>Selected: {picked}</Text>
</Card>
