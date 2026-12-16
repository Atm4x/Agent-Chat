ui;
<Graphics width={620} height={140} centered={true}>
  <SceneRect at={[12,38]} size={[222,45]} radius={9} fill="#351f26"/>
  <SceneRect at={[404,38]} size={[204,45]} radius={9} fill="#142d23"/>
  <SceneLine from={[12,60]} to={[608,60]} stroke="#a1a5ad" arrowEnd={true}/>
  <SceneLine from={[234,43]} to={[234,78]} tone="danger" strokeWidth={3}/>
  <SceneLine from={[404,43]} to={[404,78]} tone="success" strokeWidth={3}/>
  <SceneLabel at={[12,4]} size={[222,28]} color="#d67c89">UNSAT</SceneLabel>
  <SceneLabel at={[404,4]} size={[204,28]} color="#42ac86">SAT</SceneLabel>
  <SceneLabel at={[204,80]} size={[60,24]}>−cN</SceneLabel>
  <SceneLabel at={[374,80]} size={[60,24]}>0</SceneLabel>
  <ScenePolyline points={[[234,110],[234,117],[404,117],[404,110]]}/>
  <SceneLabel at={[204,117]} size={[230,22]}>Линейный разрыв</SceneLabel>
</Graphics>
