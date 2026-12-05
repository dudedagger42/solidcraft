{
 "features": [
  {
   "axis": [
    0.0,
    0.0,
    1.0
   ],
   "base": [
    0.0,
    0.0,
    0.0
   ],
   "body_names": [
    "Shaft"
   ],
   "height": "40",
   "id": 1,
   "name": "Cylinder1",
   "operation": "new_body",
   "param_names": [
    "d1",
    "d2"
   ],
   "radius": "20",
   "requested_body_names": [
    "Shaft"
   ],
   "suppressed": false,
   "type": "cylinder"
  },
  {
   "id": 2,
   "name": "Groove",
   "plane": {
    "name": "YZ",
    "type": "origin"
   },
   "sketch": {
    "constraints": [
     {
      "id": "k1",
      "l": 0,
      "type": "horizontal"
     },
     {
      "id": "k2",
      "l": 2,
      "type": "horizontal"
     },
     {
      "id": "k3",
      "l": 1,
      "type": "vertical"
     },
     {
      "id": "k4",
      "l": 3,
      "type": "vertical"
     }
    ],
    "counters": {
     "k": 4,
     "l": 4,
     "p": 4
    },
    "curves": [
     {
      "a": 1,
      "b": 2,
      "construction": false,
      "id": "l1",
      "type": "line"
     },
     {
      "a": 2,
      "b": 3,
      "construction": false,
      "id": "l2",
      "type": "line"
     },
     {
      "a": 3,
      "b": 4,
      "construction": false,
      "id": "l3",
      "type": "line"
     },
     {
      "a": 4,
      "b": 1,
      "construction": false,
      "id": "l4",
      "type": "line"
     }
    ],
    "points": [
     {
      "fixed": true,
      "id": "origin",
      "pos": [
       0.0,
       0.0
      ]
     },
     {
      "fixed": false,
      "id": "p1",
      "pos": [
       18.0,
       5.0
      ]
     },
     {
      "fixed": false,
      "id": "p2",
      "pos": [
       22.0,
       5.0
      ]
     },
     {
      "fixed": false,
      "id": "p3",
      "pos": [
       22.0,
       9.0
      ]
     },
     {
      "fixed": false,
      "id": "p4",
      "pos": [
       18.0,
       9.0
      ]
     }
    ]
   },
   "suppressed": false,
   "type": "sketch"
  },
  {
   "axis": [
    0.0,
    0.0,
    1.0
   ],
   "base": [
    0.0,
    0.0,
    0.0
   ],
   "id": 3,
   "name": "Coil1",
   "operation": "cut",
   "param_names": [
    "d3",
    "d4"
   ],
   "pitch": "10",
   "section": "circular",
   "sketch": 2,
   "suppressed": false,
   "targets": [
    "Shaft"
   ],
   "turns": "2",
   "type": "coil"
  },
  {
   "axis": [
    0.0,
    0.0,
    1.0
   ],
   "base": [
    100.0,
    0.0,
    0.0
   ],
   "body_names": [
    "Coil"
   ],
   "diameter": "40",
   "id": 4,
   "name": "Coil2",
   "operation": "new_body",
   "param_names": [
    "d5",
    "d6",
    "d7",
    "d8"
   ],
   "pitch": "8",
   "requested_body_names": [
    "Coil"
   ],
   "section": "square",
   "section_size": "4",
   "suppressed": false,
   "turns": "1.5",
   "type": "coil"
  },
  {
   "id": 5,
   "name": "Refs",
   "param_names": [
    "d9"
   ],
   "plane": {
    "base": {
     "name": "XY",
     "type": "origin"
    },
    "distance": "60 mm",
    "type": "offset"
   },
   "sketch": {
    "constraints": [],
    "counters": {
     "j": 5,
     "l": 3,
     "p": 8
    },
    "curves": [
     {
      "a": 1,
      "b": 2,
      "construction": false,
      "id": "l1",
      "link": "j1",
      "type": "line"
     },
     {
      "a": 5,
      "b": 6,
      "construction": false,
      "id": "l2",
      "link": "j4",
      "type": "line"
     },
     {
      "a": 7,
      "b": 8,
      "construction": false,
      "id": "l3",
      "link": "j5",
      "type": "line"
     }
    ],
    "links": [
     {
      "face_name": "F3:face:8",
      "id": "j1",
      "kind": "project",
      "source": {
       "at": [
        0.0,
        18.999999999999996,
        7.0
       ],
       "body": "Shaft",
       "type": "face"
      }
     },
     {
      "edge_name": "F1:side#[F1:bottom]|F3:face:8",
      "id": "j2",
      "kind": "project",
      "source": {
       "at": [
        0.0,
        19.999999999999993,
        7.0
       ],
       "body": "Shaft",
       "type": "edge"
      }
     },
     {
      "edge_name": "F1:side#[F1:top]|F3:face:11",
      "id": "j3",
      "kind": "project",
      "source": {
       "at": [
        9.797174393178824e-15,
        19.999999999999996,
        27.0
       ],
       "body": "Shaft",
       "type": "edge"
      }
     },
     {
      "face_name": "F4:face:3",
      "id": "j4",
      "kind": "project",
      "source": {
       "at": [
        120.0,
        0.0,
        0.0
       ],
       "body": "Coil",
       "type": "face"
      }
     },
     {
      "face_name": "F4:face:7",
      "id": "j5",
      "kind": "project",
      "source": {
       "at": [
        79.99999999999999,
        7.347880794884123e-15,
        11.999999999999998
       ],
       "body": "Coil",
       "type": "face"
      }
     }
    ],
    "points": [
     {
      "fixed": true,
      "id": "origin",
      "pos": [
       0.0,
       0.0
      ]
     },
     {
      "fixed": true,
      "id": "p1",
      "link": "j1",
      "pos": [
       0.0,
       18.0
      ]
     },
     {
      "fixed": true,
      "id": "p2",
      "link": "j1",
      "pos": [
       0.0,
       19.999999999999993
      ]
     },
     {
      "fixed": true,
      "id": "p3",
      "link": "j2",
      "pos": [
       0.0,
       19.999999999999993
      ]
     },
     {
      "fixed": true,
      "id": "p4",
      "link": "j3",
      "pos": [
       9.797174393178821e-15,
       19.999999999999996
      ]
     },
     {
      "fixed": true,
      "id": "p5",
      "link": "j4",
      "pos": [
       118.0,
       0.0
      ]
     },
     {
      "fixed": true,
      "id": "p6",
      "link": "j4",
      "pos": [
       122.0,
       0.0
      ]
     },
     {
      "fixed": true,
      "id": "p7",
      "link": "j5",
      "pos": [
       82.0,
       6.613092715395704e-15
      ]
     },
     {
      "fixed": true,
      "id": "p8",
      "link": "j5",
      "pos": [
       78.0,
       8.082668874372532e-15
      ]
     }
    ]
   },
   "suppressed": false,
   "type": "sketch"
  }
 ],
 "format": "solidcraft/78",
 "name": "Untitled",
 "next_component_color_index": 0,
 "next_id": 6,
 "params": [],
 "units": "mm"
}
