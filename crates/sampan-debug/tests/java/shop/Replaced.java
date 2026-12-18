package shop;

class Replaced {
    static String word() {
        return "old"; // @word
    }

    static void main() throws InterruptedException {
        for (int i = 0; i < 3; i++) {
            System.out.println(word()); // @says
        }
    }
}
