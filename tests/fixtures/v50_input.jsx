state note = "";
state previous = "";
state changes = 0;
state guard = 1;
<Column>
<Input bind={note} label="Note" onChange={(next, old) => {setPrevious(old);setChanges(changes+1);setGuard(next == "!" ? 1/0 : 1);}}/>
<Text>Current: {note}</Text>
<Text>Previous: {previous}</Text>
<Value label="Accepted edits" value={changes}/>
<Button onClick={() => setNote("preset")}>Preset</Button>
</Column>
