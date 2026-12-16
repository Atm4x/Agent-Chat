ui;
<Graphics width={620} height={270} centered={true}>
  <SceneLine from={[50,205]} to={[592,205]} stroke="#657181"/>
  <SceneLine from={[50,205]} to={[50,16]} stroke="#657181"/>
  <SceneCurve from={[50,194]} control1={[210,190]} control2={[215,0]} to={[320,23]} stroke="#ce943f" strokeWidth={3}/>
  <SceneCurve from={[320,23]} control1={[435,30]} control2={[470,190]} to={[592,205]} stroke="#ce943f" strokeWidth={3}/>
  <SceneCurve from={[50,194]} control1={[250,178]} control2={[450,181]} to={[592,205]} stroke="#42ac86" dash={[7,7]} strokeWidth={2}/>
  <SceneLabel at={[260,0]} size={[100,22]} color="#ce943f">Ω(n)</SceneLabel>
  <SceneLabel at={[26,210]} size={[80,28]}>Вход</SceneLabel>
  <SceneLabel at={[535,210]} size={[80,28]}>Итог</SceneLabel>
  <SceneCircle center={[20,255]} radius={5} tone="warning"/>
  <SceneLabel at={[32,242]} size={[285,28]} align="start" fontSize={12}>Явные последовательные слияния</SceneLabel>
  <SceneCircle center={[337,255]} radius={5} tone="success"/>
  <SceneLabel at={[349,242]} size={[269,28]} align="start" fontSize={12}>Глобальный сертификат</SceneLabel>
</Graphics>
