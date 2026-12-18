package shop.app;

import java.io.InputStream;
import java.util.Properties;
import shop.core.Order;
import shop.core.OrderService;
import shop.core.OrderServiceImpl;

public class ShopApplication {

    public static void main(String[] args) throws Exception {
        Properties settings = new Properties();
        try (InputStream in = ShopApplication.class.getResourceAsStream("/shop.properties")) {
            settings.load(in);
        }
        OrderService orders = new OrderServiceImpl();
        Order order = orders.create("舢板").add("Tea", "12.50", 2).add("Cup", "8.00", 1);
        orders.pay(order);
        System.out.println("Shop " + settings.getProperty("version") + " is open");
        System.out.println("Order " + order.getId() + " costs " + order.total());
        System.out.println("Paid: " + orders.findByState(Order.State.PAID).size());
        if (args.length > 0) {
            throw new IllegalStateException("Closed for " + args[0]);
        }
    }
}
