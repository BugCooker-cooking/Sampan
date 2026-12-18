package shop.app;

import shop.core.Order;

public class ShopApplication {

    public static void main(String[] args) {
        Order order = new Order().add("12.50", 2).add("8.00", 1);
        order.pay();
        System.out.println("Order costs " + order.total() + ", paid: " + order.isPaid());
    }
}
