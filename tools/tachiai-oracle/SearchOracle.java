// Multi-ply reference oracle for the TachiAI search port (tests/search.rs). Drives the installed
// BGBlitz 3.4.x engine (bgblitz.bot.tachiai.p.f(), TachiAI6_nf) by reflection
// and prints JSON lines. Money play, centred cube (XGID match length 0).
//
// Commands (stdin, one per line):
//   eval <ply> same|flip <XGID>
//       o.evaluate(board, x, y, eq, ply, new c(position)); y = x (same) or -x.
//       Prints the raw Equity fields (equity field as stored, not recomputed).
//   choose <ply> <nResults> same|flip <d1> <d2> <XGID>
//       o.chooseMove(board, x, y, d1, d2, eq, ply, nResults, ctx): the ranked
//       plays with their resulting absolute boards and Equity fields.
//   choose1 <n> same|flip <d1> <d2> <XGID>
//       o.chooseMove1ply(board, x, y, d1, d2, eq, n, ctx).
//   moves <d1> <d2> <XGID>
//       BGBlitz's move list (Board.a(x,d1,d2,list)) in generation order with
//       resulting boards and Board.hashCode().
//   zobrist     Board.b (the 896-entry Zobrist table).
//   filter <n>  setMultiSearchFilter(n).
//   cache on|off, bebop on|off, tiebreak on|off.
// Absolute boards: index p = White's point p (White positive), 0 = Black's
// bar, 25 = White's bar, as neondojo-tachiai's Board::from_absolute.

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

public final class SearchOracle {
    static Object engine;
    static Class<?> O, BOARD, EQ, CTX, POS, XGID, MOVE, MEP;
    static Method evaluate, chooseMove, chooseMove1ply, boardMoves, applyMove, boardClone;
    static Field boardC, mepMove, mepEq;
    static Field[] eqFields;
    static final String[] EQ_NAMES = {"equity", "myWins", "myGammon", "myBackGammon", "oppWins", "oppGammon", "oppBackGammon", "stdDeviation", "matchEquity", "useMatchEquity"};

    public static void main(String[] args) throws Exception {
        Class.forName("fbut.neuralnet.g").getField("a").setBoolean(null, true);
        O = Class.forName("bgblitz.bot.tachiai.o");
        BOARD = Class.forName("bgblitz.Board");
        EQ = Class.forName("bgblitz.bot.Equity");
        CTX = Class.forName("bgblitz.bot.tachiai.c");
        POS = Class.forName("bgblitz.Position");
        XGID = Class.forName("bgblitz.XGID");
        MOVE = Class.forName("bgblitz.Move");
        MEP = Class.forName("bgblitz.play.MoveEquityPair");
        engine = Class.forName("bgblitz.bot.tachiai.p").getMethod("f").invoke(null);
        O.getMethod("setUseCache", boolean.class).invoke(engine, false);
        O.getMethod("setNoise", double.class).invoke(engine, 0.0);
        O.getMethod("setUseBebop", boolean.class).invoke(engine, true);
        Class.forName("bgblitz.bebop.c").getMethod("a", boolean.class).invoke(null, true);
        evaluate = O.getMethod("evaluate", BOARD, int.class, int.class, EQ, int.class, CTX);
        chooseMove = O.getMethod("chooseMove", BOARD, int.class, int.class, int.class, int.class, EQ, int.class, int.class, CTX);
        chooseMove1ply = engine.getClass().getMethod("chooseMove1ply", BOARD, int.class, int.class, int.class, int.class, EQ, int.class, CTX);
        boardMoves = BOARD.getMethod("a", int.class, int.class, int.class, List.class);
        applyMove = BOARD.getMethod("a", MOVE);
        boardClone = BOARD.getMethod("clone");
        boardC = BOARD.getDeclaredField("c");
        boardC.setAccessible(true);
        mepMove = MEP.getField("move");
        mepEq = MEP.getField("eq");
        eqFields = new Field[EQ_NAMES.length];
        for (int k = 0; k < EQ_NAMES.length; k++) {
            eqFields[k] = EQ.getDeclaredField(EQ_NAMES[k]);
            eqFields[k].setAccessible(true);
        }
        System.err.println("engine " + engine.getClass().getName());

        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        String line;
        while ((line = in.readLine()) != null) {
            line = line.trim();
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] a = line.split("\\s+");
            try {
                switch (a[0]) {
                    case "eval" -> System.out.println(eval(Integer.parseInt(a[1]), a[2].equals("flip"), a[3]));
                    case "choose" -> System.out.println(choose(Integer.parseInt(a[1]), Integer.parseInt(a[2]), a[3].equals("flip"), Integer.parseInt(a[4]), Integer.parseInt(a[5]), a[6], false));
                    case "choose1" -> System.out.println(choose(1, Integer.parseInt(a[1]), a[2].equals("flip"), Integer.parseInt(a[3]), Integer.parseInt(a[4]), a[5], true));
                    case "best" -> System.out.println(best(Integer.parseInt(a[1]), a[2].equals("flip"), Integer.parseInt(a[3]), Integer.parseInt(a[4]), a[5]));
                    case "moves" -> System.out.println(moves(Integer.parseInt(a[1]), Integer.parseInt(a[2]), a[3]));
                    case "zobrist" -> {
                        Field b = BOARD.getDeclaredField("b");
                        b.setAccessible(true);
                        System.out.println("{\"zobrist\":" + java.util.Arrays.toString((int[]) b.get(null)) + "}");
                    }
                    case "filter" -> O.getMethod("setMultiSearchFilter", int.class).invoke(engine, Integer.parseInt(a[1]));
                    case "cache" -> O.getMethod("setUseCache", boolean.class).invoke(engine, a[1].equals("on"));
                    case "bebop" -> O.getMethod("setUseBebop", boolean.class).invoke(engine, a[1].equals("on"));
                    case "tiebreak" -> Class.forName("bgblitz.bebop.c").getMethod("a", boolean.class).invoke(null, a[1].equals("on"));
                    default -> System.out.println("{\"error\":\"unknown command\"}");
                }
            } catch (Throwable t) {
                Throwable c = t;
                while (c.getCause() != null) c = c.getCause();
                System.out.println("{\"error\":" + q(c.toString()) + ",\"line\":" + q(line) + "}");
            }
            System.out.flush();
        }
        System.exit(0);
    }

    static Object[] position(String xgid) throws Exception {
        Object pos = POS.getConstructor(XGID).newInstance(XGID.getConstructor(String.class).newInstance(xgid));
        Object board = POS.getField("board").get(pos);
        int who = POS.getField("whosOn").getShort(pos);
        Object ctx = CTX.getConstructor(POS).newInstance(pos);
        return new Object[] {pos, board, who, ctx};
    }

    static String abs(Object board) throws Exception {
        byte[] c = (byte[]) boardC.get(board);
        StringBuilder sb = new StringBuilder("[").append(c[24]);
        for (int p = 1; p <= 24; p++) sb.append(',').append(c[24 - p]);
        return sb.append(',').append(c[25]).append(']').toString();
    }

    static String eqJson(Object eq) throws Exception {
        StringBuilder sb = new StringBuilder("{");
        for (int k = 0; k < eqFields.length; k++) {
            if (k > 0) sb.append(',');
            sb.append('"').append(EQ_NAMES[k]).append("\":").append(eqFields[k].get(eq));
        }
        return sb.append('}').toString();
    }

    static String eval(int ply, boolean flip, String xgid) throws Exception {
        Object[] p = position(xgid);
        int who = (Integer) p[2];
        int y = flip ? -who : who;
        Object eq = EQ.getConstructor().newInstance();
        long t0 = System.nanoTime();
        evaluate.invoke(engine, p[1], who, y, eq, ply, p[3]);
        long ns = System.nanoTime() - t0;
        return "{\"cmd\":\"eval\",\"ply\":" + ply + ",\"xgid\":" + q(xgid) + ",\"x\":" + who + ",\"y\":" + y
            + ",\"board\":" + abs(p[1]) + ",\"eq\":" + eqJson(eq) + ",\"ns\":" + ns + "}";
    }

    static String choose(int ply, int n, boolean flip, int d1, int d2, String xgid, boolean oneply) throws Exception {
        Object[] p = position(xgid);
        int who = (Integer) p[2];
        int y = flip ? -who : who;
        Object eq = EQ.getConstructor().newInstance();
        long t0 = System.nanoTime();
        Object[] res = oneply
            ? (Object[]) chooseMove1ply.invoke(engine, p[1], who, y, d1, d2, eq, n, p[3])
            : (Object[]) chooseMove.invoke(engine, p[1], who, y, d1, d2, eq, ply, n, p[3]);
        long ns = System.nanoTime() - t0;
        StringBuilder sb = new StringBuilder("{\"cmd\":\"").append(oneply ? "choose1" : "choose").append("\",\"ply\":").append(ply)
            .append(",\"n\":").append(n).append(",\"xgid\":").append(q(xgid)).append(",\"x\":").append(who).append(",\"y\":").append(y)
            .append(",\"dice\":[").append(d1).append(',').append(d2).append("],\"board\":").append(abs(p[1]))
            .append(",\"eq\":").append(eqJson(eq)).append(",\"ns\":").append(ns).append(",\"plays\":");
        if (res == null) return sb.append("null}").toString();
        sb.append('[');
        boolean first = true;
        for (Object mep : res) {
            if (!first) sb.append(',');
            first = false;
            if (mep == null) { sb.append("null"); continue; }
            Object b = boardClone.invoke(p[1]);
            applyMove.invoke(b, mepMove.get(mep));
            sb.append("{\"move\":").append(q(String.valueOf(mepMove.get(mep)))).append(",\"board\":").append(abs(b))
                .append(",\"eq\":").append(eqJson(mepEq.get(mep))).append('}');
        }
        return sb.append("]}").toString();
    }

    // i.a(Board,x,y,d1,d2,Equity,ply,ctx): the play chosen for one roll and its value.
    static String best(int ply, boolean flip, int d1, int d2, String xgid) throws Exception {
        Object[] p = position(xgid);
        int who = (Integer) p[2];
        int y = flip ? -who : who;
        Object eq = EQ.getConstructor().newInstance();
        Method m = engine.getClass().getMethod("a", BOARD, int.class, int.class, int.class, int.class, EQ, int.class, CTX);
        Object mep = m.invoke(engine, p[1], who, y, d1, d2, eq, ply, p[3]);
        StringBuilder sb = new StringBuilder("{\"cmd\":\"best\",\"ply\":").append(ply).append(",\"xgid\":").append(q(xgid))
            .append(",\"x\":").append(who).append(",\"y\":").append(y).append(",\"dice\":[").append(d1).append(',').append(d2)
            .append("],\"board\":").append(abs(p[1])).append(",\"eq\":").append(eqJson(eq)).append(",\"play\":");
        if (mep == null) return sb.append("null}").toString();
        Object b = boardClone.invoke(p[1]);
        applyMove.invoke(b, mepMove.get(mep));
        return sb.append("{\"move\":").append(q(String.valueOf(mepMove.get(mep)))).append(",\"board\":").append(abs(b))
            .append(",\"eq\":").append(eqJson(mepEq.get(mep))).append("}}").toString();
    }

    static String moves(int d1, int d2, String xgid) throws Exception {
        Object[] p = position(xgid);
        int who = (Integer) p[2];
        List<Object> list = new ArrayList<>();
        int n = (Integer) boardMoves.invoke(p[1], who, d1, d2, list);
        StringBuilder sb = new StringBuilder("{\"cmd\":\"moves\",\"xgid\":").append(q(xgid)).append(",\"x\":").append(who)
            .append(",\"dice\":[").append(d1).append(',').append(d2).append("],\"count\":").append(n).append(",\"board\":")
            .append(abs(p[1])).append(",\"hash\":").append(p[1].hashCode()).append(",\"moves\":[");
        for (int k = 0; k < n; k++) {
            if (k > 0) sb.append(',');
            Object b = boardClone.invoke(p[1]);
            applyMove.invoke(b, list.get(k));
            sb.append("{\"move\":").append(q(String.valueOf(list.get(k)))).append(",\"board\":").append(abs(b))
                .append(",\"hash\":").append(b.hashCode()).append('}');
        }
        return sb.append("]}").toString();
    }

    static String q(String s) {
        return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }
}
