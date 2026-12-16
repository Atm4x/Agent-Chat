state turned = false;
state toolVisible = true;
state picked = "";
state clicks = 0;

<Card title="Kinematic chain">
  <Row>
    <Button onClick={() => setTurned(!turned)}>Rotate joint</Button>
    <Button onClick={() => setToolVisible(!toolVisible)}>Toggle tool</Button>
  </Row>
  <Graphics width={480} height={300} selection="picked" centered={true}>
    <SceneShape id="guide" geometry={{kind:"polyline",points:[[110,40],[110,250]]}} stroke="#344455" dash={[4,4]}/>
    <SceneGroup translate={[110,90]} rotation={turned ? 1.5707963267948966 : 0}>
      <SceneShape id="arm" geometry={{kind:"rounded_rect",at:[0,-7],size:[110,14],radius:7}} fill="#547fae"/>
      <SceneShape id="base" geometry={{kind:"circle",center:[0,0],radius:10}} fill="#91bce4"/>
      <SceneLabel at={[-30,-42]} size={[60,24]}>Base</SceneLabel>
      <SceneGroup translate={[110,0]} rotation={turned ? -1.5707963267948966 : 0} scale={1.5} visible={toolVisible}>
        <SceneShape id="forearm" geometry={{kind:"rounded_rect",at:[0,-6],size:[60,12],radius:6}} fill="#497f79"/>
        <SceneShape id="elbow" geometry={{kind:"circle",center:[0,0],radius:8}} fill="#87c5b9"/>
        <SceneShape id="tool" geometry={{kind:"rounded_rect",at:[60,-12],size:[24,24],radius:4}} fill="#0b827e" selectable={true} onClick={() => setClicks(clicks+1)}/>
        <SceneLabel at={[42,-42]} size={[60,24]} value={clicks}/>
      </SceneGroup>
    </SceneGroup>
  </Graphics>
  <Text>Selected: {picked}</Text>
  <Value label="Tool clicks" value={clicks}/>
</Card>
